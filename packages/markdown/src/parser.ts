/**
 * The parser API shared by every host: the WASM module (`index.ts`), the
 * Node-API addon (`node.ts`) and the React Native JSI module
 * (`react-native.ts`). Each host parses into the binary format that
 * `decode.ts` reads.
 */
import { blockCount, decodeBlock, decodeDocument } from "./decode.ts";
import { recordParse } from "./stats.ts";
import {
	type BlockNode,
	FEATURES,
	type InlineNode,
	OPT_IN_FEATURES,
	type ParseOptions,
	type RuleSpec,
} from "./types.ts";

const FLAG_INLINE_ONLY = 1 << 0;

export const FLAG_POSITIONS = 1 << 1;
export const UNIT_UTF16 = 1 << 3;
const DEFAULT_FEATURES = OPT_IN_FEATURES.reduce(
	(bits, feature) => bits & ~(1 << FEATURES.indexOf(feature)),
	(1 << FEATURES.length) - 1,
);

interface ParseBuffers {
	words: Uint32Array;
	/** The UTF-8 string table, decoded. */
	strings: string;
}

/** A host's parser. `features`, `flags` and `limits` are packed as for `fmd_parse`. */
export interface ParserHandle {
	readonly ruleNames: readonly string[];
	/** `words` may be overwritten by the host's next parse. */
	parse(content: string, features: number, flags: number, limits: number): ParseBuffers;
	dispose(): void;
}

/** Creates a host parser from a JSON rule spec, or `""` for the built-in syntax. */
export type CreateHandle = (rules: string) => ParserHandle;

const featureBits = (features: ParseOptions["features"]) => {
	let bits = DEFAULT_FEATURES;

	if (features) {
		for (let index = 0; index < FEATURES.length; index++) {
			const enabled = features[FEATURES[index]!];

			if (enabled === false) {
				bits &= ~(1 << index);
			} else if (enabled === true) {
				bits |= 1 << index;
			}
		}
	}

	return bits;
};

const depthLimit = (value: number | undefined, name: string, maximum: number) => {
	if (value === undefined) {
		return 0;
	}

	if (!Number.isInteger(value) || value < 1 || value > maximum) {
		throw new RangeError(`${name} must be an integer between 1 and ${maximum}`);
	}

	return value;
};

/** A parse result whose blocks are turned into objects only when read. */
export interface LazyDocument {
	/** Number of top-level blocks. */
	readonly length: number;
	/** Top-level block `index`, decoded on first access. */
	block(index: number): BlockNode;
	/** Every top-level block. */
	blocks(): BlockNode[];
}

export interface MarkdownParser {
	/** Custom rule names, as they appear in custom nodes' `value.rule`. */
	readonly ruleNames: readonly string[];
	parse(content: string, options?: ParseOptions): BlockNode[];
	/** Parses without block syntax: headings, lists, quotes and blank lines stay text. */
	parseInline(content: string, options?: ParseOptions): InlineNode[];
	/**
	 * Parses, but builds each top-level block's objects only when it is read.
	 * For very large content rendered a part at a time.
	 */
	parseLazy(content: string, options?: ParseOptions): LazyDocument;
	/** Frees the native parser. The object must not be used afterwards. */
	dispose(): void;
}

/** The public parsing functions, bound to one host. */
export const bindParser = (createHandle: CreateHandle) => {
	/** A parser with extra syntax. Throws when a rule spec is invalid. */
	const createParser = (rules: RuleSpec[] = []): MarkdownParser => {
		const handle = createHandle(rules.length > 0 ? JSON.stringify(rules) : "");

		const run = (content: string, options: ParseOptions | undefined, inlineOnly: boolean) => {
			const limits =
				depthLimit(options?.maxListDepth, "maxListDepth", 0xff) |
				(depthLimit(options?.maxInlineDepth, "maxInlineDepth", 0xffff) << 8);
			const flags = UNIT_UTF16 | (options?.positions ? FLAG_POSITIONS : 0) | (inlineOnly ? FLAG_INLINE_ONLY : 0);

			return handle.parse(content, featureBits(options?.features), flags, limits);
		};

		const parseBlocks = (content: string, options: ParseOptions | undefined, inlineOnly: boolean) => {
			const started = performance.now();
			const { words, strings } = run(content, options, inlineOnly);
			const blocks = decodeDocument(words, strings, handle.ruleNames);

			recordParse(performance.now() - started, content.length);

			return blocks;
		};

		return {
			get ruleNames() {
				return handle.ruleNames;
			},
			parse: (content, options) => parseBlocks(content, options, false),
			parseInline: (content, options) => {
				const [paragraph] = parseBlocks(content, options, true);

				return paragraph?.type === "paragraph" ? paragraph.value : [];
			},
			parseLazy: (content, options) => {
				const started = performance.now();
				const result = run(content, options, false);
				// Hosts may reuse their output buffers, so the result is copied out.
				const words = result.words.slice();
				const { strings } = result;
				const ruleNames = handle.ruleNames;
				const decoded = new Array<BlockNode | undefined>(blockCount(words));
				const block = (index: number) => (decoded[index] ??= decodeBlock(words, strings, ruleNames, index));

				recordParse(performance.now() - started, content.length);

				return {
					length: decoded.length,
					block,
					blocks: () => Array.from({ length: decoded.length }, (_, index) => block(index)),
				};
			},
			dispose: () => handle.dispose(),
		};
	};

	let defaultParser: MarkdownParser | null = null;

	const getDefaultParser = () => (defaultParser ??= createParser());

	return {
		createParser,
		/** Parses markdown into blocks with the built-in syntax. */
		parse: (content: string, options?: ParseOptions): BlockNode[] => getDefaultParser().parse(content, options),
		/** Parses markdown, building each top-level block's objects only when it is read. */
		parseLazy: (content: string, options?: ParseOptions): LazyDocument =>
			getDefaultParser().parseLazy(content, options),
		/** Parses markdown as a single run of inline content. */
		parseInline: (content: string, options?: ParseOptions): InlineNode[] =>
			getDefaultParser().parseInline(content, options),
	};
};
