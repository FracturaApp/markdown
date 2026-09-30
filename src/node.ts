/**
 * Fractura markdown through the Node-API addon, for Node, Bun and Electron's
 * main process.
 *
 * Call `initMarkdown()` once before parsing; after that `parse` is
 * synchronous.
 */
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

import { bindParser, type ParserHandle } from "./parser";

export type { LazyDocument, MarkdownParser } from "./parser";
export { getParseStats, type ParseStats, resetParseStats } from "./stats";
export * from "./types";

interface Addon {
	NativeParser: new (rules: string) => ParserHandle;
}

/** Where `bun run --cwd packages/markdown build` puts the addon. */
export const MARKDOWN_ADDON_PATH = fileURLToPath(new URL("../dist/node/fractura_markdown.node", import.meta.url));

let addon: Addon | null = null;

/**
 * Loads the addon. Safe to call more than once; later calls reuse the first
 * load. Packaged Electron apps pass the addon's path outside the asar archive.
 */
export const initMarkdown = async (addonPath = MARKDOWN_ADDON_PATH): Promise<void> => {
	addon ??= createRequire(import.meta.url)(addonPath) as Addon;
};

export const isMarkdownReady = () => addon !== null;

const createHandle = (rules: string): ParserHandle => {
	if (!addon) {
		throw new Error("Call initMarkdown() before parsing markdown");
	}

	const parser = new addon.NativeParser(rules);
	const ruleNames = parser.ruleNames;

	return {
		ruleNames,
		parse: (content, features, flags, limits) => parser.parse(content, features, flags, limits),
		dispose: () => parser.dispose(),
	};
};

export const { createParser, parse, parseInline, parseLazy } = bindParser(createHandle);
