/**
 * The simple-markdown rule set Fractura shipped before the native parser,
 * minus React output. Differential tests and benchmarks compare the native
 * parser against this oracle, so parse behaviour must stay byte-for-byte
 * identical to the old `web-shared` rules.
 */
import SimpleMarkdown, { type Capture, type Parser, type ParserRule, type State } from "@khanacademy/simple-markdown";

type AstNode = { type: string; [key: string]: unknown };

const EMOJI_REGEX =
	/(?:\p{Emoji_Presentation}|\p{Extended_Pictographic})(?:️)?(?:‍(?:\p{Emoji_Presentation}|\p{Extended_Pictographic})(?:️)?)*(?:\p{Emoji_Modifier})?/gu;

const splitInlineEmojis = (content: string): AstNode[] => {
	const nodes: AstNode[] = [];
	let lastIndex = 0;

	for (const match of content.matchAll(EMOJI_REGEX)) {
		if (/^[0-9#*]$/.test(match[0])) {
			continue;
		}

		if (match.index > lastIndex) {
			nodes.push({ type: "text", content: content.slice(lastIndex, match.index) });
		}

		nodes.push({ type: "unicodeEmoji", content: match[0] });
		lastIndex = match.index + match[0].length;
	}

	if (nodes.length === 0) {
		return [{ type: "text", content }];
	}

	if (lastIndex < content.length) {
		nodes.push({ type: "text", content: content.slice(lastIndex) });
	}

	return nodes;
};

const TEXT_REGEXP = /^[\s\S]+?(?=[^0-9A-Za-z\sÀ-￿]|\n\n| {2,}\n|\w+:\S|[0-9]+\.|$)/;

const textRule: ParserRule = {
	...SimpleMarkdown.defaultRules.text,
	match: SimpleMarkdown.anyScopeRegex(TEXT_REGEXP),
	parse: (capture: Capture) => splitInlineEmojis(capture[0]!),
};

const paragraphRule: ParserRule = SimpleMarkdown.defaultRules.paragraph;

const BLOCK_QUOTE_MATCH_REGEX = /^( *>>> +([\s\S]*))|^( *>(?!>>) +[^\n]*(\n *>(?!>>) +[^\n]*)*\n?)/;
const BLOCK_QUOTE_LOOKBEHIND_REGEX = /^$|\n *$/;
const BLOCK_QUOTE_TRIPLE_ARROW_TRIM_REGEX = /^ *>>> ?/;
const BLOCK_QUOTE_SINGLE_ARROW_TRIM_REGEX = /^ *> ?/gm;

const blockQuoteRule: ParserRule = {
	...SimpleMarkdown.defaultRules.blockQuote,
	match: (source: string, state: State) => {
		if (state.allowBlockQuote === false) {
			return null;
		}

		const prevCaptureStr = state.prevCapture != null ? state.prevCapture[0] : "";
		const isStartOfLine = BLOCK_QUOTE_LOOKBEHIND_REGEX.test(prevCaptureStr);

		if (!isStartOfLine || state.inQuote || state.nested) {
			return null;
		}

		return BLOCK_QUOTE_MATCH_REGEX.exec(source);
	},
	parse: (capture: Capture, parse: Parser, state: State) => {
		const rawContent = capture[0]!;
		const isRestOfMessage = Boolean(BLOCK_QUOTE_TRIPLE_ARROW_TRIM_REGEX.exec(rawContent));
		const regexToUse = isRestOfMessage ? BLOCK_QUOTE_TRIPLE_ARROW_TRIM_REGEX : BLOCK_QUOTE_SINGLE_ARROW_TRIM_REGEX;
		const content = rawContent.replace(regexToUse, "");
		const isCurrentlyInQuote = state.inQuote || false;
		const isCurrentlyInline = state.inline || false;

		state.inQuote = true;

		if (!isRestOfMessage) {
			state.inline = true;
		}

		const result = parse(content, state);

		state.inQuote = isCurrentlyInQuote;
		state.inline = isCurrentlyInline;

		if (result.length === 0) {
			result.push({ type: "text", content: " " });
		}

		return { content: result, type: "blockQuote" };
	},
};

const codeBlockRule: ParserRule = {
	order: SimpleMarkdown.defaultRules.codeBlock.order,
	match: (source: string) => /^```(?:([a-z0-9_+\-.]+?)?\n)?\n*([^\n][^]*?)\n*```/i.exec(source),
	parse: (capture: Capture, _parse: Parser, state: State) => ({
		lang: capture[1] ?? "",
		content: capture[2] ?? "",
		inQuote: state.inQuote || false,
		raw: capture[0],
	}),
};

const strikethroughRule: ParserRule = {
	order: SimpleMarkdown.defaultRules.u.order,
	match: (source: string, state: State, prevCapture: string) => {
		if (state.allowStrikethrough === false) {
			return null;
		}

		return SimpleMarkdown.inlineRegex(/^~~([\s\S]+?)~~(?!_)/)(source, state, prevCapture);
	},
	parse: SimpleMarkdown.defaultRules.u.parse,
};

const gated = (rule: ParserRule, flag: string): ParserRule => ({
	...rule,
	match: (source: string, state: State, prevCapture: string) => {
		if (state[flag] === false) {
			return null;
		}

		return rule.match(source, state, prevCapture);
	},
});

const inlineCodeRule: ParserRule = SimpleMarkdown.defaultRules.inlineCode;
const strongRule = gated(SimpleMarkdown.defaultRules.strong, "allowBold");
const emRule = gated(SimpleMarkdown.defaultRules.em, "allowItalic");
const underlineRule = gated(SimpleMarkdown.defaultRules.u, "allowUnderline");
const linkRule = gated(SimpleMarkdown.defaultRules.link, "allowLinks");
const autolinkRule = gated(SimpleMarkdown.defaultRules.autolink, "allowAutolinks");

const urlRule: ParserRule = {
	...SimpleMarkdown.defaultRules.url,
	match: (source: string, state: State) => {
		if (state.allowAutolinks === false || !state.inline) {
			return null;
		}

		const matches = /^((?:https?|steam):\/\/[^\s<]+[^<.,:;"'\]\s])/.exec(source);

		if (matches != null) {
			let indexOfPosition = 0;
			let match = matches[0];

			for (let i = match.length - 1; i >= 0; i--) {
				if (match[i] !== ")") {
					break;
				}

				const index = match.indexOf("(", indexOfPosition);

				if (index === -1) {
					match = match.slice(0, match.length - 1);
					break;
				} else {
					indexOfPosition = index + 1;
				}
			}

			matches[0] = matches[1] = match;
		}

		return matches;
	},
};

const customEmojiRule: ParserRule = {
	order: textRule.order,
	match: (source: string, state: State) => {
		if (state.allowCustomEmoji === false) {
			return null;
		}

		return /^<(a)?:(\w+):(\d+)>/.exec(source);
	},
	parse: (capture: Capture) => ({ emojiId: capture[3], name: capture[2], animated: capture[1] === "a" }),
};

const unicodeEmojiRule: ParserRule = {
	order: textRule.order,
	match: () => null,
	parse: () => ({ content: "" }),
};

const mentionRule: ParserRule = {
	order: textRule.order,
	match: (source: string, state: State) => {
		if (state.allowMentions === false) {
			return null;
		}

		return /^<@!?(\d+)>|^(@(?:everyone|here))/.exec(source);
	},
	parse: (capture: Capture) => ({ userId: capture[1], roleName: capture[2] }),
};

const roleMentionRule: ParserRule = {
	order: textRule.order,
	match: (source: string, state: State) => {
		if (state.allowMentions === false) {
			return null;
		}

		return /^<@&(\d+)>/.exec(source);
	},
	parse: (capture: Capture) => ({ roleId: capture[1] }),
};

const channelRule: ParserRule = {
	order: textRule.order,
	match: (source: string, state: State) => {
		if (state.allowMentions === false) {
			return null;
		}

		return /^<#(\d+)>/.exec(source);
	},
	parse: (capture: Capture) => ({ channelId: capture[1] }),
};

const TIMESTAMP_REGEX = /^<t:(-?\d{1,17})(?::(t|T|d|D|f|F|s|S|R))?>/;

const timestampRule: ParserRule = {
	order: textRule.order - 1,
	match: (source: string, state: State) => {
		if (state.allowTimestamp === false) {
			return null;
		}

		return TIMESTAMP_REGEX.exec(source);
	},
	parse: (capture: Capture) => ({ timestamp: capture[1], format: capture[2] || "f" }),
};

const spoilerRule: ParserRule = {
	order: textRule.order,
	match: (source: string, state: State) => {
		if (state.allowSpoiler === false) {
			return null;
		}

		return /^\|\|([\s\S]+?)\|\|/.exec(source);
	},
	parse: (capture: Capture, parse: Parser, state: State) => ({ content: parse(capture[1]!, state) }),
};

const subtextRule: ParserRule = {
	order: SimpleMarkdown.defaultRules.heading.order,
	match: (source: string, state: State) => {
		if (state.allowSubtext === false) {
			return null;
		}

		const prevCaptureStr = state.prevCapture == null ? "" : state.prevCapture[0];

		if (prevCaptureStr && !/\n *$/.test(prevCaptureStr) && prevCaptureStr !== "") {
			return null;
		}

		return /^-# +([^\n]+)(\n|$)/.exec(source);
	},
	parse: (capture: Capture, parse: Parser, state: State) => {
		const oldInline = state.inline;

		state.inline = true;

		const content = parse(capture[1]!, state);

		state.inline = oldInline;

		return { content };
	},
};

const LIST_LOOKBEHIND_REGEX = /(?:^|\n)( *)$/;
const LIST_BULLET_REGEX = "(?:[*-]|\\d+\\.)";
const LIST_ITEM_PREFIX = "( *)(" + LIST_BULLET_REGEX + ") +";
const LIST_ITEM_PREFIX_REGEX = new RegExp("^" + LIST_ITEM_PREFIX);
const LIST_ITEM_REGEX = new RegExp(
	LIST_ITEM_PREFIX + "[^\\n]*(?:\\n(?!\\1" + LIST_BULLET_REGEX + " )[^\\n]*)*(\\n|$)",
	"gm",
);
const LIST_BLOCK_END_REGEX = /\n{2,}$/;
const LIST_ITEM_END_REGEX = / *\n$/;

const listRule: ParserRule = {
	...SimpleMarkdown.defaultRules.list,
	match: (source: string, state: State) => {
		if (!state.allowList) {
			return null;
		}

		const prevCaptureStr = state.prevCapture == null ? "" : state.prevCapture[0];
		const isStartOfLineCapture = LIST_LOOKBEHIND_REGEX.exec(prevCaptureStr);

		if (isStartOfLineCapture != null) {
			const listRegex = new RegExp(
				"^( *)(" + LIST_BULLET_REGEX + ") [\\s\\S]+?(?:\\n(?! )(?!\\1" + LIST_BULLET_REGEX + " )|$)",
			);

			return listRegex.exec(source);
		}

		return null;
	},
	parse: (capture: Capture, parse: Parser, state: State) => {
		const bullet = capture[2]!;
		const ordered = bullet.length > 1;
		const start = ordered ? +bullet : undefined;
		const items = capture[0]!.replace(LIST_BLOCK_END_REGEX, "\n").match(LIST_ITEM_REGEX);

		if (items == null) {
			return { ordered, start, items: [] };
		}

		let lastItemWasAParagraph = false;
		const itemContent = items.map((item: string, index: number) => {
			const prefixCapture = LIST_ITEM_PREFIX_REGEX.exec(item);
			const space = prefixCapture != null ? prefixCapture[0].length : 0;
			const spaceRegex = new RegExp("^ {1," + space + "}", "gm");
			const content = item.replace(spaceRegex, "").replace(LIST_ITEM_PREFIX_REGEX, "");
			const isLastItem = index === items.length - 1;
			const containsBlocks = content.indexOf("\n\n") !== -1;
			const thisItemIsAParagraph = containsBlocks || (isLastItem && lastItemWasAParagraph);

			lastItemWasAParagraph = thisItemIsAParagraph;

			const oldStateInline = state.inline;
			const oldStateList = state._list;

			state._list = true;

			let adjustedContent;

			if (thisItemIsAParagraph) {
				state.inline = false;
				adjustedContent = content.replace(LIST_ITEM_END_REGEX, "\n\n");
			} else {
				state.inline = true;
				adjustedContent = content.replace(LIST_ITEM_END_REGEX, "");
			}

			const result = parse(adjustedContent, state).map((node) => {
				if (node.type === "text" && typeof node.content === "string") {
					node.content = node.content.replace(/\n+\s*$/, "");
				}

				return node;
			});

			state.inline = oldStateInline;
			state._list = oldStateList;

			return result;
		});

		return { ordered, start, items: itemContent };
	},
};

const headingRule: ParserRule = {
	...SimpleMarkdown.defaultRules.heading,
	match: (source: string, state: State, prevCapture: string) => {
		if (!state.allowHeading) {
			return null;
		}

		if (prevCapture == null || prevCapture === "" || prevCapture.match(/\n$/) != null) {
			return SimpleMarkdown.anyScopeRegex(/^ *(#{1,3})(?:\s+)((?![#]+)[^\n]+?)#*\s*(?:\n|$)/)(
				source,
				state,
				prevCapture,
			);
		}

		return null;
	},
};

const ALL_RULES = {
	newline: SimpleMarkdown.defaultRules.newline,
	paragraph: paragraphRule,
	escape: SimpleMarkdown.defaultRules.escape,
	blockQuote: blockQuoteRule,
	codeBlock: codeBlockRule,
	autolink: autolinkRule,
	url: urlRule,
	link: linkRule,
	strong: strongRule,
	em: emRule,
	u: underlineRule,
	br: SimpleMarkdown.defaultRules.br,
	inlineCode: inlineCodeRule,
	roleMention: roleMentionRule,
	mention: mentionRule,
	channel: channelRule,
	customEmoji: customEmojiRule,
	unicodeEmoji: unicodeEmojiRule,
	timestamp: timestampRule,
	s: strikethroughRule,
	spoiler: spoilerRule,
	heading: headingRule,
	subtext: subtextRule,
	list: listRule,
	text: textRule,
};

// eslint-disable-next-line @typescript-eslint/no-unused-vars
const { blockQuote: _bq, codeBlock: _cb, br: _br, ...INLINE_REPLY_BASE } = ALL_RULES;

const INLINE_REPLY_RULES = {
	...INLINE_REPLY_BASE,
	inlineCode: {
		...inlineCodeRule,
		match: (source: string, state: State, prevCapture: string) =>
			codeBlockRule.match(source, state, prevCapture) ?? inlineCodeRule.match(source, state, prevCapture),
		parse: (capture: Capture) => ({ content: capture[2] ?? capture[1] ?? capture[0] }),
	},
};

const parser = SimpleMarkdown.parserFor(ALL_RULES);
const inlineReplyParser = SimpleMarkdown.parserFor(INLINE_REPLY_RULES);

export type ReferenceOptions = Record<string, boolean | undefined> & { formatInline?: boolean };

export const referenceParse = (content: string, options: ReferenceOptions = {}): AstNode[] => {
	const run = options.formatInline ? inlineReplyParser : parser;

	return run(content, { inline: true, ...options }) as AstNode[];
};
