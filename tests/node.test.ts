import { join } from "node:path";

import { beforeAll, describe, expect, test } from "bun:test";

import * as wasm from "../src";
import * as node from "../src/node";
import { CASES } from "./cases";

const RULES: wasm.RuleSpec[] = [
	{ name: "highlight", kind: "delimiter", delimiter: "==" },
	{ name: "ticket", kind: "inline", pattern: "#([A-Z]+)-(\\d+)" },
	{ name: "callout", kind: "block", pattern: "!!! (\\w+) (.+)", content: 2 },
];

beforeAll(async () => {
	await wasm.initMarkdown(await Bun.file(join(import.meta.dir, "../dist/parser.wasm")).arrayBuffer());
	await node.initMarkdown();
});

describe("the Node addon matches the WASM module", () => {
	test.each(CASES)("%j", (content) => {
		expect(node.parse(content)).toEqual(wasm.parse(content));
		expect(node.parse(content, { positions: true })).toEqual(wasm.parse(content, { positions: true }));
		expect(node.parseInline(content, { positions: true })).toEqual(wasm.parseInline(content, { positions: true }));
		expect(node.parseLazy(content).blocks()).toEqual(wasm.parse(content));
		expect(node.parse(content, { features: { images: true, alerts: true } })).toEqual(
			wasm.parse(content, { features: { images: true, alerts: true } }),
		);
	});

	test("custom rules", () => {
		const nodeParser = node.createParser(RULES);
		const wasmParser = wasm.createParser(RULES);
		const content = "!!! warn ==hot== #CORE-1\n==a **b**== #X-2";

		expect(nodeParser.ruleNames).toEqual(["highlight", "ticket", "callout"]);
		expect(nodeParser.parse(content)).toEqual(wasmParser.parse(content));
		nodeParser.dispose();
		wasmParser.dispose();
	});

	test("options", () => {
		const options = { features: { mentions: false, codeBlocks: false }, maxListDepth: 1, maxInlineDepth: 2 };
		const content = "- a\n  - b <@1>\n**_~~x~~_** ```c```";

		expect(node.parse(content, options)).toEqual(wasm.parse(content, options));
	});
});

test("invalid rules and disposed parsers throw", () => {
	expect(() => node.createParser([{ name: "bold", kind: "delimiter", delimiter: "==" }])).toThrow(/bold/);

	const parser = node.createParser();

	parser.dispose();
	expect(() => parser.parse("a")).toThrow(/disposed/);
});
