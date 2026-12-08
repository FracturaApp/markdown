/**
 * Decoder for the parser's binary output (`crates/fractura-markdown/src/encode.rs`).
 *
 * The word stream is walked once; every string is a slice of the string
 * table, which is decoded from UTF-8 a single time per parse.
 */
import type { AlertKind, BlockNode, InlineNode, Span, TableAlign, TimestampFormat } from "./types.ts";

const BINARY_MAGIC = 0x464d4432;

const NO_STRING = 0xffffffff;

const TEXT = 0;
const BOLD = 1;
const ITALIC = 2;
const UNDERLINE = 3;
const STRIKETHROUGH = 4;
const SPOILER = 5;
const CODE = 6;
const CODE_BLOCK = 7;
const LINK = 8;
const MENTION = 9;
const EMOJI = 10;
const TIMESTAMP = 11;
const CUSTOM = 12;
const IMAGE = 13;
const PARAGRAPH = 20;
const HEADING = 21;
const SUBTEXT = 22;
const BLOCK_QUOTE = 23;
const LIST = 24;
const EMPTY = 26;
const CUSTOM_BLOCK = 27;
const TABLE = 28;
const ALERT = 31;

const FORMATTING = ["", "bold", "italic", "underline", "strikethrough", "spoiler"] as const;
const LINK_KINDS = ["url", "autolink", "masked"] as const;
const MENTION_KINDS = ["user", "role", "channel", "everyone", "here", "command"] as const;
const ALERT_KINDS: readonly AlertKind[] = ["note", "tip", "important", "warning", "caution", "danger"];
const ALIGNMENTS: Record<string, TableAlign> = { l: "left", c: "center", r: "right", "-": null };

type AnyNode = InlineNode | BlockNode;

const NO_WORDS = new Uint32Array(0);

let words: Uint32Array = NO_WORDS;
let strings = "";
let cursor = 0;
let positions = false;
let ruleNames: readonly string[] = [];

const readString = (): string => {
	const offset = words[cursor]!;
	const length = words[cursor + 1]!;

	cursor += 2;

	return strings.slice(offset, offset + length);
};

const readOptionalString = (): string | null => (words[cursor] === NO_STRING ? ((cursor += 2), null) : readString());

const readSpan = (): Span => {
	const span = {
		start: words[cursor]!,
		end: words[cursor + 1]!,
		innerStart: words[cursor + 2]!,
		innerEnd: words[cursor + 3]!,
	};

	cursor += 4;

	return span;
};

const readList = <T extends AnyNode>(): T[] => {
	const count = words[cursor++]!;
	const nodes = new Array<T>(count);

	for (let index = 0; index < count; index++) {
		nodes[index] = readNode() as T;
	}

	return nodes;
};

const readCells = (): InlineNode[][] => {
	const count = words[cursor++]!;
	const cells = new Array<InlineNode[]>(count);

	for (let index = 0; index < count; index++) {
		cells[index] = readList<InlineNode>();
	}

	return cells;
};

const readNode = (): AnyNode => {
	const head = words[cursor++]!;
	const tag = head & 0xff;
	const aux = (head >>> 8) & 0xffff;
	const flags = head >>> 24;
	const span = positions ? readSpan() : undefined;
	let node: AnyNode;

	switch (tag) {
		case TEXT: {
			node = { type: "text", value: readString() };
			break;
		}
		case BOLD:
		case ITALIC:
		case UNDERLINE:
		case STRIKETHROUGH:
		case SPOILER: {
			node = { type: FORMATTING[tag]!, value: readList<InlineNode>() };
			break;
		}
		case CODE: {
			node = { type: "code", value: readString() };
			break;
		}
		case CODE_BLOCK: {
			const lang = readOptionalString();

			node = { type: "codeBlock", value: { lang, content: readString() } };
			break;
		}
		case LINK: {
			const url = readString();

			node =
				aux === 2
					? { type: "link", value: { type: "masked", value: { url, content: readList<InlineNode>() } } }
					: { type: "link", value: { type: LINK_KINDS[aux] as "url" | "autolink", value: { url } } };
			break;
		}
		case MENTION: {
			const kind = MENTION_KINDS[aux]!;

			if (kind === "everyone" || kind === "here") {
				node = { type: "mention", value: { type: kind } };
			} else if (kind === "command") {
				const name = readString();

				node = { type: "mention", value: { type: "command", value: { name, id: readString() } } };
			} else {
				node = { type: "mention", value: { type: kind, value: readString() } };
			}

			break;
		}
		case EMOJI: {
			if (aux === 0) {
				node = { type: "emoji", value: { type: "unicode", value: readString() } };
			} else {
				const id = readString();

				node = {
					type: "emoji",
					value: { type: "custom", value: { id, name: readString(), animated: (flags & 1) !== 0 } },
				};
			}

			break;
		}
		case TIMESTAMP: {
			const magnitude = words[cursor + 1]! + words[cursor + 2]! * 4294967296;
			const timestamp = words[cursor] === 1 ? -magnitude : magnitude;

			cursor += 3;
			node = { type: "timestamp", value: { timestamp, format: String.fromCharCode(aux) as TimestampFormat } };
			break;
		}
		case CUSTOM:
		case CUSTOM_BLOCK: {
			const captureCount = words[cursor++]!;
			const captures = new Array<string | null>(captureCount);

			for (let index = 0; index < captureCount; index++) {
				captures[index] = readOptionalString();
			}

			const rule = ruleNames[aux]!;

			node =
				(flags & 1) !== 0
					? { type: "custom", value: { rule, captures, content: readList<InlineNode>() } }
					: { type: "custom", value: { rule, captures } };
			break;
		}
		case IMAGE: {
			const url = readString();

			node = { type: "image", value: { url, alt: readString() } };
			break;
		}
		case PARAGRAPH: {
			node = { type: "paragraph", value: readList<InlineNode>() };
			break;
		}
		case HEADING: {
			node = { type: "heading", value: { level: aux as 1 | 2 | 3, content: readList<InlineNode>() } };
			break;
		}
		case SUBTEXT: {
			node = { type: "subtext", value: readList<InlineNode>() };
			break;
		}
		case BLOCK_QUOTE: {
			node = { type: "blockQuote", value: readList<BlockNode>() };
			break;
		}
		case LIST: {
			const ordered = (flags & 1) !== 0;
			const start = ordered ? words[cursor++]! : null;
			const itemCount = words[cursor++]!;
			const items = new Array<BlockNode[]>(itemCount);

			for (let index = 0; index < itemCount; index++) {
				items[index] = readList<BlockNode>();
			}

			node = { type: "list", value: { ordered, start, items } };
			break;
		}
		case TABLE: {
			const align = Array.from(readString(), (code) => ALIGNMENTS[code]!);
			const rowCount = words[cursor++]! - 1;
			const header = readCells();
			const rows = new Array<InlineNode[][]>(rowCount);

			for (let index = 0; index < rowCount; index++) {
				rows[index] = readCells();
			}

			node = { type: "table", value: { align, header, rows } };
			break;
		}
		case ALERT: {
			node = { type: "alert", value: { kind: ALERT_KINDS[aux] ?? "note", content: readList<BlockNode>() } };
			break;
		}
		case EMPTY: {
			node = { type: "empty" };
			break;
		}
		default: {
			throw new Error(`Unknown markdown node tag ${tag}`);
		}
	}

	if (span) {
		node.span = span;
	}

	return node;
};

const load = (wordData: Uint32Array, stringTable: string, names: readonly string[]) => {
	if (wordData[0] !== BINARY_MAGIC) {
		throw new Error("Markdown parser returned an unrecognized result");
	}

	words = wordData;
	strings = stringTable;
	ruleNames = names;
	positions = (wordData[1]! & 1) !== 0;
};

const release = () => {
	words = NO_WORDS;
	strings = "";
};

/** Decodes one parse result. `wordData` must start with the header. */
export const decodeDocument = (wordData: Uint32Array, stringTable: string, names: readonly string[]): BlockNode[] => {
	load(wordData, stringTable, names);
	cursor = 3;

	try {
		return readList<BlockNode>();
	} finally {
		release();
	}
};

/** Number of top-level blocks in a parse result. */
export const blockCount = (wordData: Uint32Array) => wordData[3]!;

/** Decodes only top-level block `index`, using the result's block index. */
export const decodeBlock = (
	wordData: Uint32Array,
	stringTable: string,
	names: readonly string[],
	index: number,
): BlockNode => {
	load(wordData, stringTable, names);
	cursor = wordData[wordData[2]! + index]!;

	try {
		return readNode() as BlockNode;
	} finally {
		release();
	}
};
