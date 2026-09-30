/**
 * Fractura markdown through the JSI module in `react-native/cpp`, for iOS and
 * Android. Metro picks this entry through the `react-native` export condition.
 *
 * The module is linked into the app, so `initMarkdown()` only keeps the API
 * the same as the other hosts.
 */
import { bindParser, type ParserHandle } from "./parser";
import NativeFracturaMarkdown from "./react-native/NativeFracturaMarkdown";

export type { LazyDocument, MarkdownParser } from "./parser";
export { getParseStats, type ParseStats, resetParseStats } from "./stats";
export * from "./types";

/** The object `createParser` returns; its functions call straight into C++. */
interface JsiParser {
	ruleNames: string[];
	parse(content: string, features: number, flags: number, limits: number): { words: ArrayBuffer; strings: string };
	dispose(): void;
}

export const initMarkdown = async (): Promise<void> => {};

export const isMarkdownReady = () => true;

const createHandle = (rules: string): ParserHandle => {
	const { ruleNames, parse, dispose } = NativeFracturaMarkdown.createParser(rules) as JsiParser;

	return {
		ruleNames,
		parse: (content, features, flags, limits) => {
			const { words, strings } = parse(content, features, flags, limits);

			return { words: new Uint32Array(words), strings };
		},
		dispose,
	};
};

export const { createParser, parse, parseInline, parseLazy } = bindParser(createHandle);
