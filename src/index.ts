/**
 * Fractura markdown: the native parser compiled to WASM.
 *
 * Call `initMarkdown()` once before parsing; after that `parse` is
 * synchronous.
 */
import { bindParser, type ParserHandle } from "./parser";

export type { LazyDocument, MarkdownParser } from "./parser";
export { getParseStats, type ParseStats, resetParseStats } from "./stats";
export * from "./types";

/** Prebuilt parser, refreshed from `main` now and then, for frontends that skip the Rust build. */
export const MARKDOWN_WASM_FALLBACK_URL = "https://cas.fractura.org/fallbacks/markdown/parser.wasm";

/** Must match `ABI_VERSION` in `crates/ffi/src/lib.rs`. */
const ABI_VERSION = 3;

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

/** A native parser in the module, recreated after the module is replaced. */
const createHandle = (rules: string): ParserHandle => {
	const spec = encoder.encode(rules);
	let handle = 0;
	let handleGeneration = -1;
	let names: string[] = [];
	let disposed = false;

	const connect = (): number => {
		const exports = ready();

		if (disposed) {
			throw new Error("Markdown parser was disposed");
		}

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

	connect();

	return {
		get ruleNames() {
			return names;
		},
		parse: (content, features, flags, limits) => {
			const parser = connect();
			const exports = ready();

			try {
				const length = writeInput(exports, content);
				const status = exports.fmd_parse(parser, inputPointer, length, features, flags, limits);

				if (status !== 0) {
					throw new Error(`Markdown parse failed: ${lastError(exports)}`);
				}

				// A replaced instance leaves these views on the old memory, which stays readable.
				return {
					words: new Uint32Array(
						exports.memory.buffer,
						exports.fmd_result_words(parser) >>> 0,
						exports.fmd_result_words_len(parser) >>> 0,
					),
					strings: readUtf8(
						exports,
						exports.fmd_result_strings(parser) >>> 0,
						exports.fmd_result_strings_len(parser) >>> 0,
					),
				};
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
		},
		dispose: () => {
			if (wasm && handleGeneration === generation && handle) {
				wasm.fmd_parser_free(handle);
			}

			handle = 0;
			handleGeneration = -1;
			disposed = true;
		},
	};
};

export const { createParser, parse, parseInline, parseLazy } = bindParser(createHandle);
