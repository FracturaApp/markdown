import { join } from "node:path";

import { beforeAll, describe, expect, test } from "bun:test";

import {
	createParser,
	FEATURES,
	getParseStats,
	initMarkdown,
	parse,
	parseInline,
	parseLazy,
	type RuleSpec,
} from "../src";
import { CASES } from "./cases";

const wasmPath = join(import.meta.dir, "../dist/parser.wasm");

/** The opt-in features on, so every construct is compared with the reference, which parses with all of them. */
const EVERYTHING = { features: { images: true, alerts: true } };

interface RawExports {
	memory: WebAssembly.Memory;
	fmd_alloc(length: number): number;
	fmd_free(pointer: number, length: number): void;
	fmd_parser_new(rules: number, length: number): number;
	fmd_parse(parser: number, input: number, length: number, features: number, flags: number, limits: number): number;
	fmd_result_json(parser: number): number;
	fmd_result_json_len(parser: number): number;
}

let raw: RawExports;

/** The Rust JSON encoder's output, parsed: the reference the JS decoder must reproduce. */
const referenceJson = (content: string, rules: RuleSpec[] = [], positions = false): unknown => {
	const encoded = new TextEncoder().encode(content);
	const spec = rules.length > 0 ? new TextEncoder().encode(JSON.stringify(rules)) : new Uint8Array(0);
	const specPointer = raw.fmd_alloc(spec.length);

	new Uint8Array(raw.memory.buffer, specPointer, spec.length).set(spec);

	const parser = raw.fmd_parser_new(specPointer, spec.length);
	const input = raw.fmd_alloc(Math.max(encoded.length, 1));

	new Uint8Array(raw.memory.buffer, input, encoded.length).set(encoded);
	expect(
		raw.fmd_parse(
			parser,
			input,
			encoded.length,
			(1 << FEATURES.length) - 1,
			(1 << 2) | (1 << 3) | (positions ? 2 : 0),
			0,
		),
	).toBe(0);

	const json = new TextDecoder().decode(
		new Uint8Array(raw.memory.buffer, raw.fmd_result_json(parser), raw.fmd_result_json_len(parser)),
	);

	return JSON.parse(json);
};

beforeAll(async () => {
	const bytes = await Bun.file(wasmPath).arrayBuffer();

	await initMarkdown(bytes);

	const instance = await WebAssembly.instantiate(bytes, {});

	raw = instance.instance.exports as unknown as RawExports;
});

describe("binary decoding matches the Rust JSON encoder", () => {
	test.each(CASES)("%j", (content) => {
		expect(parse(content, EVERYTHING)).toEqual(referenceJson(content) as never);
		expect(parse(content, { ...EVERYTHING, positions: true })).toEqual(referenceJson(content, [], true) as never);
	});

	test("custom rules", () => {
		const rules: RuleSpec[] = [
			{ name: "highlight", kind: "delimiter", delimiter: "==" },
			{ name: "ticket", kind: "inline", pattern: "#([A-Z]+)-(\\d+)" },
			{ name: "callout", kind: "block", pattern: "!!! (\\w+) (.+)", content: 2 },
		];
		const parser = createParser(rules);
		const content = "!!! warn ==hot== #CORE-1\n==a **b**== #X-2";

		expect(parser.ruleNames).toEqual(["highlight", "ticket", "callout"]);
		expect(parser.parse(content)).toEqual(referenceJson(content, rules) as never);
		parser.dispose();
	});

	test("random syntax soup", () => {
		const pieces = [
			"*",
			"**",
			"_",
			"~~",
			"||",
			"`",
			"```",
			"[",
			"](",
			")",
			"<@1>",
			"> ",
			"- ",
			"# ",
			"\n",
			"\n\n",
			"a",
			" ",
			"😀",
			"é",
			"https://x.com",
			"\\",
			"|",
			"-|-",
			":-:",
			"![",
			"](attachment://x)",
			"> [!NOTE] ",
		];
		let seed = 7;

		for (let round = 0; round < 300; round++) {
			let content = "";

			for (let piece = 0; piece < 1 + (round % 40); piece++) {
				seed = (seed * 1103515245 + 12345) % 2147483648;
				content += pieces[seed % pieces.length];
			}

			expect(parse(content, { ...EVERYTHING, positions: true })).toEqual(referenceJson(content, [], true) as never);
		}
	});
});

describe("api", () => {
	test("positions are UTF-16 offsets into the input", () => {
		const content = "😀 **b**";
		const [paragraph] = parse(content, { positions: true });

		expect(paragraph?.type).toBe("paragraph");

		const bold = paragraph?.type === "paragraph" ? paragraph.value[2] : undefined;

		expect(bold?.span).toEqual({ start: 3, end: 8, innerStart: 5, innerEnd: 6 });
		expect(content.slice(bold!.span!.start, bold!.span!.end)).toBe("**b**");
	});

	test("features can be switched off", () => {
		expect(parse("**a** <@1>", { features: { bold: false, mentions: false } })).toEqual([
			{ type: "paragraph", value: [{ type: "text", value: "**a** <@1>" }] },
		]);
	});

	test("images and alerts are opt-in", () => {
		const content = "> [!TIP] Hi\n> ![a](attachment://x)";

		expect(parse(content)).toEqual([
			{
				type: "blockQuote",
				value: [{ type: "paragraph", value: [{ type: "text", value: "[!TIP] Hi\n![a](attachment://x)" }] }],
			},
		]);
		expect(parse(content, EVERYTHING)).toEqual([
			{
				type: "alert",
				value: {
					kind: "tip",
					content: [
						{
							type: "paragraph",
							value: [
								{ type: "text", value: "Hi\n" },
								{ type: "image", value: { url: "attachment://x", alt: "a" } },
							],
						},
					],
				},
			},
		]);
	});

	test("parseLazy decodes the same blocks on demand", () => {
		const content = CASES.join("\n\n");
		const lazy = parseLazy(content, { positions: true });
		const eager = parse(content, { positions: true });

		expect(lazy.length).toBe(eager.length);
		expect(lazy.block(eager.length - 1)).toEqual(eager[eager.length - 1]!);
		expect(lazy.blocks()).toEqual(eager);
		parse("a different parse reuses the module's buffers");
		expect(lazy.block(0)).toEqual(eager[0]!);
	});

	test("parseInline ignores block syntax", () => {
		expect(parseInline("# a\n- b")).toEqual([{ type: "text", value: "# a\n- b" }]);
	});

	test("invalid rules and disposed parsers throw", () => {
		expect(() => createParser([{ name: "bold", kind: "delimiter", delimiter: "==" }])).toThrow(/bold/);

		const parser = createParser();

		parser.dispose();
		expect(() => parser.parse("a")).toThrow(/disposed/);
	});

	test("out-of-range depth limits throw", () => {
		expect(() => parse("a", { maxListDepth: 256 })).toThrow(RangeError);
		expect(() => parse("a", { maxListDepth: 0 })).toThrow(RangeError);
		expect(() => parse("a", { maxInlineDepth: 65_536 })).toThrow(RangeError);
		expect(() => parse("a", { maxInlineDepth: 1.5 })).toThrow(RangeError);
		expect(parse("a", { maxListDepth: 255, maxInlineDepth: 65_535 })).toHaveLength(1);
	});

	test("large input reuses and grows the input buffer", () => {
		const content = "**bold** and _italic_ with <@123> and https://example.com/path\n".repeat(20_000);
		const blocks = parse(content);

		expect(blocks).toHaveLength(1);
		expect(getParseStats().totalParses).toBeGreaterThan(0);
	});

	test("parsers keep working after a parse outgrows the memory limit", () => {
		const rules: RuleSpec[] = [{ name: "highlight", kind: "delimiter", delimiter: "==" }];
		const parser = createParser(rules);
		const huge = parser.parseLazy("a\n\n".repeat(4_000_000));

		expect(huge.length).toBe(8_000_000);
		expect(huge.block(7_999_999)).toEqual({ type: "empty" });
		expect(parser.parse("==a==")).toEqual(referenceJson("==a==", rules) as never);
		expect(parse("**b**")).toEqual(referenceJson("**b**") as never);
		parser.dispose();
	});
});
