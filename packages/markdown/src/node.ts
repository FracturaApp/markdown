/**
 * Fractura markdown for Node, Bun and Electron's main process: the prebuilt
 * Node-API addon for this platform, or the WASM module where there is none.
 *
 * Call `initMarkdown()` once before parsing; after that `parse` is
 * synchronous.
 */
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";

import { bindParser, type ParserHandle } from "./parser.ts";
import { createWasmHandle, initWasm, isWasmReady, WASM_URL } from "./wasm.ts";

export type { LazyDocument, MarkdownParser } from "./parser.ts";
export { getParseStats, type ParseStats, resetParseStats } from "./stats.ts";
export * from "./types.ts";

interface Addon {
	NativeParser: new (rules: string) => ParserHandle;
}

/** The optional dependency holding each platform's prebuilt addon, by `${process.platform}-${process.arch}`. */
const PLATFORM_PACKAGES: Partial<Record<string, string>> = {
	"darwin-arm64": "@fractura/markdown-darwin-arm64",
	"darwin-x64": "@fractura/markdown-darwin-x64",
	"linux-arm64": "@fractura/markdown-linux-arm64-gnu",
	"linux-x64": "@fractura/markdown-linux-x64-gnu",
	"win32-x64": "@fractura/markdown-win32-x64-msvc",
};

let addon: Addon | null = null;

/** The platform package's addon, or null when it is not installed or cannot load here (a musl Linux, say). */
const loadPlatformAddon = (): Addon | null => {
	const name = PLATFORM_PACKAGES[`${process.platform}-${process.arch}`];

	if (!name) {
		return null;
	}

	try {
		return createRequire(import.meta.url)(name) as Addon;
	} catch {
		return null;
	}
};

/**
 * Loads the parser: the addon at `addonPath` when given, else this
 * platform's prebuilt addon, else the WASM module. Safe to call more than
 * once; later calls reuse the first load. Packaged Electron apps pass the
 * addon's path outside the asar archive.
 */
export const initMarkdown = async (addonPath?: string): Promise<void> => {
	if (addon || isWasmReady()) {
		return;
	}

	addon = addonPath ? (createRequire(import.meta.url)(addonPath) as Addon) : loadPlatformAddon();

	if (!addon) {
		await initWasm(await readFile(WASM_URL));
	}
};

export const isMarkdownReady = () => addon !== null || isWasmReady();

const createHandle = (rules: string): ParserHandle => {
	if (!addon) {
		return createWasmHandle(rules);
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
