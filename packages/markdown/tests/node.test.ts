import {
	copyFileSync,
	cpSync,
	mkdirSync,
	mkdtempSync,
	readdirSync,
	readFileSync,
	rmSync,
	writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { beforeAll, describe, expect, test } from "bun:test";

import * as wasm from "../src";
import * as node from "../src/node";
import { CASES } from "./cases";

const ROOT = join(import.meta.dir, "..");
const ADDON_PATH = join(ROOT, "dist/node/fractura_markdown.node");

const RULES: wasm.RuleSpec[] = [
	{ name: "highlight", kind: "delimiter", delimiter: "==" },
	{ name: "ticket", kind: "inline", pattern: "#([A-Z]+)-(\\d+)" },
	{ name: "callout", kind: "block", pattern: "!!! (\\w+) (.+)", content: 2 },
];

beforeAll(async () => {
	await wasm.initMarkdown(await Bun.file(join(ROOT, "dist/parser.wasm")).arrayBuffer());
	await node.initMarkdown(ADDON_PATH);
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

/** Runs `src/node.ts` from a copy in a temp directory, where it finds only what `setup` puts there. */
const parseInCopy = (content: string, setup: (directory: string) => void): unknown => {
	const directory = mkdtempSync(join(tmpdir(), "fractura-markdown-"));

	try {
		cpSync(join(ROOT, "src"), join(directory, "src"), { recursive: true });
		setup(directory);

		const script = `
			import { initMarkdown, parse } from "./src/node.ts";
			await initMarkdown();
			console.log(JSON.stringify(parse(${JSON.stringify(content)})));
		`;
		const result = Bun.spawnSync([process.execPath, "-e", script], { cwd: directory });

		expect(result.stderr.toString()).toBe("");

		return JSON.parse(result.stdout.toString());
	} finally {
		rmSync(directory, { recursive: true, force: true });
	}
};

describe("without an addon path", () => {
	const content = CASES.join("\n");

	test("it loads the platform package, with no WASM module to fall back to", () => {
		const platformPackage = readdirSync(join(ROOT, "npm"))
			.map((platform) => JSON.parse(readFileSync(join(ROOT, "npm", platform, "package.json"), "utf8")))
			.find((manifest) => manifest.os.includes(process.platform) && manifest.cpu.includes(process.arch));

		expect(platformPackage).toBeDefined();

		const blocks = parseInCopy(content, (directory) => {
			const packageDirectory = join(directory, "node_modules", platformPackage.name);

			mkdirSync(packageDirectory, { recursive: true });
			writeFileSync(join(packageDirectory, "package.json"), JSON.stringify(platformPackage));
			copyFileSync(ADDON_PATH, join(packageDirectory, platformPackage.main));
		});

		expect(blocks).toEqual(wasm.parse(content));
	});

	test("it falls back to the WASM module when there is no platform package", () => {
		const blocks = parseInCopy(content, (directory) => {
			mkdirSync(join(directory, "dist"));
			copyFileSync(join(ROOT, "dist/parser.wasm"), join(directory, "dist/parser.wasm"));
		});

		expect(blocks).toEqual(wasm.parse(content));
	});
});
