/**
 * Fractura markdown: the native parser compiled to WASM.
 *
 * Call `initMarkdown()` once before parsing; after that `parse` is
 * synchronous.
 */
import { blockCount, decodeBlock, decodeDocument } from "./decode";
import { recordParse } from "./stats";
import { type BlockNode, FEATURES, type InlineNode, type ParseOptions, type RuleSpec } from "./types";

export { getParseStats, type ParseStats, resetParseStats } from "./stats";
export * from "./types";

/** Prebuilt parser, refreshed from `main` now and then, for frontends that skip the Rust build. */
export const MARKDOWN_WASM_FALLBACK_URL = "https://cas.fractura.org/fallbacks/markdown/parser.wasm";

/** Must match `ABI_VERSION` in `crates/ffi/src/lib.rs`. */
const ABI_VERSION = 2;

const FLAG_INLINE_ONLY = 1 << 0;
const FLAG_POSITIONS = 1 << 1;
const UNIT_UTF16 = 1 << 3;
const ALL_FEATURES = (1 << FEATURES.length) - 1;

/** Past this much WASM memory, the instance is replaced after the parse: WASM memory never shrinks. */
const MEMORY_LIMIT = 256 * 1024 * 1024;

/**
 * Pointers and lengths come back as signed `i32`; read them with `>>> 0` so
 * addresses past 2 GiB stay positive.
 */
interface Exports {
	memory: WebAssembly.Memory;
	fmd_abi_version(): number;
	fmd_alloc(length: number): number;
	fmd_free(pointer: number, length: number): void;
	fmd_parser_new(rules: number, length: number): number;
	fmd_parser_free(parser: number): void;
	fmd_parse(parser: number, input: number, length: number, features: number, flags: number, limits: number): number;
	fmd_result_words(parser: number): number;
	fmd_result_words_len(parser: number): number;
	fmd_result_strings(parser: number): number;
	fmd_result_strings_len(parser: number): number;
	fmd_parser_rule_count(parser: number): number;
	fmd_parser_rule_name(parser: number, index: number, lengthOut: number): number;
	fmd_last_error(lengthOut: number): number;
}

export type WasmSource = string | URL | Response | BufferSource | WebAssembly.Module;

const encoder = new TextEncoder();
const decoder = new TextDecoder();

let wasmModule: WebAssembly.Module | null = null;
let wasm: Exports | null = null;
/** Bumped on every (re)instantiation so parser handles know to recreate themselves. */
let generation = 0;
let loading: Promise<void> | null = null;
let inputPointer = 0;
let inputCapacity = 0;
let scratchPointer = 0;

const compile = async (source: WasmSource): Promise<WebAssembly.Module> => {
	if (source instanceof WebAssembly.Module) {
		return source;
	}

	if (source instanceof ArrayBuffer || ArrayBuffer.isView(source)) {
		return WebAssembly.compile(source);
	}

	const response = source instanceof Response ? source : await fetch(source);

	if (!response.ok) {
		throw new Error(
			`Failed to load the markdown parser from ${response.url || String(source)}: HTTP ${response.status}`,
		);
	}

	const streamable = response.headers.get("content-type")?.startsWith("application/wasm");

	return streamable ? WebAssembly.compileStreaming(response) : WebAssembly.compile(await response.arrayBuffer());
};

/** Synchronous, so a replaced instance is ready for the very next parse; the module is small enough. */
const instantiate = (module: WebAssembly.Module) => {
	const exports = new WebAssembly.Instance(module, {}).exports as unknown as Exports;
	const version = exports.fmd_abi_version();

	if (version !== ABI_VERSION) {
		throw new Error(
			`Markdown parser ABI v${version} does not match this build (v${ABI_VERSION}). ` +
				"Build it locally with `bun run --cwd packages/markdown build`.",
		);
	}

	wasmModule = module;
	wasm = exports;
	generation++;
	inputPointer = 0;
	inputCapacity = 0;
	scratchPointer = exports.fmd_alloc(8) >>> 0;
};

/**
 * Loads the parser. Safe to call more than once; later calls reuse the first
 * load. `source` is a URL, fetch `Response`, the module's bytes, or a
 * compiled `WebAssembly.Module`.
 */
export const initMarkdown = (source: WasmSource = MARKDOWN_WASM_FALLBACK_URL): Promise<void> => {
	loading ??= compile(source)
		.then(instantiate)
		.catch((error: unknown) => {
			loading = null;
			throw error;
		});

	return loading;
};

export const isMarkdownReady = () => wasm !== null;

const ready = (): Exports => {
	if (!wasm) {
		throw new Error("Call initMarkdown() before parsing markdown");
	}

	return wasm;
};

/** Below this many bytes, building ASCII strings by hand beats a `TextDecoder` call. */
const SMALL_STRING = 64;

const readUtf8 = (exports: Exports, pointer: number, length: number) => {
	const bytes = new Uint8Array(exports.memory.buffer, pointer, length);

	if (length <= SMALL_STRING) {
		let text = "";

		for (let index = 0; index < length; index++) {
			const byte = bytes[index]!;

			if (byte >= 0x80) {
				return decoder.decode(bytes);
			}

			text += String.fromCharCode(byte);
		}

		return text;
	}

	return decoder.decode(bytes);
};

const lastError = (exports: Exports) => {
	const pointer = exports.fmd_last_error(scratchPointer) >>> 0;

	return readUtf8(exports, pointer, new Uint32Array(exports.memory.buffer, scratchPointer, 1)[0]!);
};

const INPUT_GROWTH = [1.25, 3];

/** Copies `content` into the reusable input buffer; returns its UTF-8 length. */
const writeInput = (exports: Exports, content: string): number => {
	for (const factor of INPUT_GROWTH) {
		const needed = Math.ceil(content.length * factor) + 16;

		if (inputCapacity < needed) {
			if (inputPointer) {
				exports.fmd_free(inputPointer, inputCapacity);
			}

			inputCapacity = Math.max(needed, inputCapacity * 2, 4096);
			inputPointer = exports.fmd_alloc(inputCapacity) >>> 0;
		}

		const { read, written } = encoder.encodeInto(
			content,
			new Uint8Array(exports.memory.buffer, inputPointer, inputCapacity),
		);

		if (read === content.length) {
			return written;
		}
	}

	throw new Error("Markdown input did not fit the input buffer");
};

/**
 * Swaps in a fresh instance: after a trap, which leaves the allocator in an
 * unknown state, and after huge parses, so the old memory can be reclaimed.
 */
const replaceInstance = () => {
	wasm = null;

	if (wasmModule) {
		instantiate(wasmModule);
	}
};

const featureBits = (features: ParseOptions["features"]) => {
	let bits = ALL_FEATURES;

	if (features) {
		for (let index = 0; index < FEATURES.length; index++) {
			if (features[FEATURES[index]!] === false) {
				bits &= ~(1 << index);
			}
		}
	}

	return bits;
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

/** A parser with extra syntax. Throws when a rule spec is invalid. */
export const createParser = (rules: RuleSpec[] = []): MarkdownParser => {
	const spec = rules.length > 0 ? encoder.encode(JSON.stringify(rules)) : new Uint8Array(0);
	let handle = 0;
	let handleGeneration = -1;
	let names: string[] = [];

	/** Creates the native parser, again after the module was restarted. */
	const connect = (): number => {
		const exports = ready();

		if (handleGeneration === generation) {
			return handle;
		}

		let specPointer = 0;

		if (spec.length > 0) {
			specPointer = exports.fmd_alloc(spec.length) >>> 0;
			new Uint8Array(exports.memory.buffer, specPointer, spec.length).set(spec);
		}

		const created = exports.fmd_parser_new(specPointer, spec.length);

		if (specPointer) {
			exports.fmd_free(specPointer, spec.length);
		}

		if (!created) {
			throw new Error(`Invalid markdown rules: ${lastError(exports)}`);
		}

		names = [];

		for (let index = 0, count = exports.fmd_parser_rule_count(created); index < count; index++) {
			const pointer = exports.fmd_parser_rule_name(created, index, scratchPointer) >>> 0;

			names.push(readUtf8(exports, pointer, new Uint32Array(exports.memory.buffer, scratchPointer, 1)[0]!));
		}

		handle = created;
		handleGeneration = generation;

		return handle;
	};

	/** Parses into the module's output buffers and hands them to `read`. */
	const run = <T>(
		content: string,
		options: ParseOptions | undefined,
		inlineOnly: boolean,
		read: (words: Uint32Array, strings: string) => T,
	): T => {
		const started = performance.now();
		const parser = connect();
		const exports = ready();
		let result: T;

		try {
			const length = writeInput(exports, content);
			const flags = UNIT_UTF16 | (options?.positions ? FLAG_POSITIONS : 0) | (inlineOnly ? FLAG_INLINE_ONLY : 0);
			const limits = (options?.maxListDepth ?? 0) | ((options?.maxInlineDepth ?? 0) << 8);
			const status = exports.fmd_parse(parser, inputPointer, length, featureBits(options?.features), flags, limits);

			if (status !== 0) {
				throw new Error(`Markdown parse failed: ${lastError(exports)}`);
			}

			const words = new Uint32Array(
				exports.memory.buffer,
				exports.fmd_result_words(parser) >>> 0,
				exports.fmd_result_words_len(parser) >>> 0,
			);
			const strings = readUtf8(
				exports,
				exports.fmd_result_strings(parser) >>> 0,
				exports.fmd_result_strings_len(parser) >>> 0,
			);

			result = read(words, strings);
		} catch (error) {
			if (error instanceof WebAssembly.RuntimeError) {
				replaceInstance();
			}

			throw error;
		} finally {
			if (wasm === exports && exports.memory.buffer.byteLength > MEMORY_LIMIT) {
				replaceInstance();
			}
		}

		recordParse(performance.now() - started, content.length);

		return result;
	};

	connect();

	return {
		get ruleNames() {
			return names;
		},
		parse: (content, options) =>
			run(content, options, false, (words, strings) => decodeDocument(words, strings, names)),
		parseInline: (content, options) => {
			const [paragraph] = run(content, options, true, (words, strings) => decodeDocument(words, strings, names));

			return paragraph?.type === "paragraph" ? paragraph.value : [];
		},
		parseLazy: (content, options) => {
			// The module reuses its output buffers, so the result is copied out.
			const [words, strings] = run(content, options, false, (words, strings) => [words.slice(), strings] as const);
			const ruleNames = names;
			const decoded = new Array<BlockNode | undefined>(blockCount(words));
			const block = (index: number) => (decoded[index] ??= decodeBlock(words, strings, ruleNames, index));

			return {
				length: decoded.length,
				block,
				blocks: () => Array.from({ length: decoded.length }, (_, index) => block(index)),
			};
		},
		dispose: () => {
			if (wasm && handleGeneration === generation && handle) {
				wasm.fmd_parser_free(handle);
			}

			handle = 0;
			handleGeneration = -1;
		},
	};
};

let defaultParser: MarkdownParser | null = null;

const getDefaultParser = () => (defaultParser ??= createParser());

/** Parses markdown into blocks with the built-in syntax. */
export const parse = (content: string, options?: ParseOptions): BlockNode[] =>
	getDefaultParser().parse(content, options);

/** Parses markdown, building each top-level block's objects only when it is read. */
export const parseLazy = (content: string, options?: ParseOptions): LazyDocument =>
	getDefaultParser().parseLazy(content, options);

/** Parses markdown as a single run of inline content. */
export const parseInline = (content: string, options?: ParseOptions): InlineNode[] =>
	getDefaultParser().parseInline(content, options);
