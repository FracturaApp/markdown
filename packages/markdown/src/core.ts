/**
 * The parser without a built-in backend: bind your own handle (a native module, say) with `bindParser`, and decode
 * with the same AST types as the default entry.
 */
export {
	bindParser,
	type CreateHandle,
	FLAG_POSITIONS,
	type LazyDocument,
	type MarkdownParser,
	type ParserHandle,
	UNIT_UTF16,
} from "./parser.ts";
export { getParseStats, type ParseStats, resetParseStats } from "./stats.ts";
export * from "./types.ts";
