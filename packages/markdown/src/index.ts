/**
 * Fractura markdown: the native parser compiled to WASM.
 *
 * Call `initMarkdown()` once before parsing; after that `parse` is
 * synchronous.
 */
import { bindParser } from "./parser.ts";
import { createWasmHandle } from "./wasm.ts";

export type { LazyDocument, MarkdownParser } from "./parser.ts";
export { getParseStats, type ParseStats, resetParseStats } from "./stats.ts";
export * from "./types.ts";
export { initWasm as initMarkdown, isWasmReady as isMarkdownReady, type WasmSource } from "./wasm.ts";

export const { createParser, parse, parseInline, parseLazy } = bindParser(createWasmHandle);
