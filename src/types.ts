/** Source position of a node, in UTF-16 offsets into the parsed string. */
export interface Span {
	start: number;
	end: number;
	/** Where the node's content starts and ends, inside its syntax. */
	innerStart: number;
	innerEnd: number;
}

interface Positioned {
	/** Present when parsed with `positions: true`. */
	span?: Span;
}

export interface TextNode extends Positioned {
	type: "text";
	value: string;
}

export interface FormattingNode extends Positioned {
	type: "bold" | "italic" | "underline" | "strikethrough" | "spoiler";
	value: InlineNode[];
}

export interface CodeNode extends Positioned {
	type: "code";
	value: string;
}

export interface CodeBlockNode extends Positioned {
	type: "codeBlock";
	value: { lang: string | null; content: string };
}

export type LinkValue =
	| { type: "url" | "autolink"; value: { url: string } }
	| { type: "masked"; value: { url: string; content: InlineNode[] } };

export interface LinkNode extends Positioned {
	type: "link";
	value: LinkValue;
}

export type MentionValue =
	| { type: "user" | "role" | "channel"; value: string }
	| { type: "everyone" | "here" }
	| { type: "command"; value: { name: string; id: string } };

export interface MentionNode extends Positioned {
	type: "mention";
	value: MentionValue;
}

export type EmojiValue =
	| { type: "unicode"; value: string }
	| { type: "custom"; value: { id: string; name: string; animated: boolean } };

export interface EmojiNode extends Positioned {
	type: "emoji";
	value: EmojiValue;
}

export type TimestampFormat = "t" | "T" | "d" | "D" | "f" | "F" | "s" | "S" | "R";

export interface TimestampNode extends Positioned {
	type: "timestamp";
	/** `timestamp` is in seconds. */
	value: { timestamp: number; format: TimestampFormat };
}

/** `![alt](url)`, with the source as written: the renderer decides what it may load. */
export interface ImageNode extends Positioned {
	type: "image";
	value: { url: string; alt: string };
}

/** A node produced by a custom rule. `captures[0]` is the whole match. */
export interface CustomNode extends Positioned {
	type: "custom";
	value: { rule: string; captures: Array<string | null>; content?: InlineNode[] };
}

export type InlineNode =
	| TextNode
	| FormattingNode
	| CodeNode
	| CodeBlockNode
	| LinkNode
	| MentionNode
	| EmojiNode
	| TimestampNode
	| ImageNode
	| CustomNode;

export interface ParagraphNode extends Positioned {
	type: "paragraph";
	value: InlineNode[];
}

export interface HeadingNode extends Positioned {
	type: "heading";
	value: { level: 1 | 2 | 3; content: InlineNode[] };
}

export interface SubtextNode extends Positioned {
	type: "subtext";
	value: InlineNode[];
}

export interface BlockQuoteNode extends Positioned {
	type: "blockQuote";
	value: BlockNode[];
}

export interface ListNode extends Positioned {
	type: "list";
	value: { ordered: boolean; start: number | null; items: BlockNode[][] };
}

/** One blank line between blocks. */
export interface EmptyNode extends Positioned {
	type: "empty";
}

export type TableAlign = "left" | "center" | "right" | null;

/**
 * A pipe table. `align` has one entry per column; each cell is a list of
 * inline nodes. Body rows may have fewer cells than columns.
 */
export interface TableNode extends Positioned {
	type: "table";
	value: { align: TableAlign[]; header: InlineNode[][]; rows: InlineNode[][][] };
}

export type AlertKind = "note" | "tip" | "important" | "warning" | "caution" | "danger";

/** A quote opening with `[!NOTE]` and the like. */
export interface AlertNode extends Positioned {
	type: "alert";
	value: { kind: AlertKind; content: BlockNode[] };
}

export type BlockNode =
	| ParagraphNode
	| HeadingNode
	| SubtextNode
	| BlockQuoteNode
	| ListNode
	| TableNode
	| AlertNode
	| EmptyNode
	| CustomNode;

/** Feature names, in the parser's bit order. */
export const FEATURES = [
	"headings",
	"subtext",
	"lists",
	"blockQuotes",
	"codeBlocks",
	"inlineCode",
	"bold",
	"italic",
	"underline",
	"strikethrough",
	"spoilers",
	"maskedLinks",
	"urls",
	"mentions",
	"customEmoji",
	"unicodeEmoji",
	"timestamps",
	"customRules",
	"tables",
	"images",
	"alerts",
] as const;

/** Features that are off unless a parse turns them on. */
export const OPT_IN_FEATURES: readonly Feature[] = ["images", "alerts"];

export type Feature = (typeof FEATURES)[number];

export interface ParseOptions {
	/** Syntax to switch off (`false`) or on (`true`); all but `OPT_IN_FEATURES` is on by default. */
	features?: Partial<Record<Feature, boolean>>;
	/** Attach `span` source positions to every node. */
	positions?: boolean;
	/** Deepest list nesting (default 10). */
	maxListDepth?: number;
	/** Deepest formatting nesting before it is flattened (default 32). */
	maxInlineDepth?: number;
}

export type RuleSpec =
	| { name: string; kind: "delimiter"; delimiter: string }
	| {
			name: string;
			kind: "inline";
			/** regex-lite syntax, anchored where the match starts; `\w`/`\d`/`\s` are ASCII-only. */
			pattern: string;
			/** Capture group parsed as inline markdown. */
			content?: number;
			/** Longest match in bytes (default 256). */
			maxLength?: number;
			caseInsensitive?: boolean;
			/** First chars a match can start with, when the pattern doesn't begin with a literal. */
			triggers?: string;
	  }
	| { name: string; kind: "block"; pattern: string; content?: number; caseInsensitive?: boolean };
