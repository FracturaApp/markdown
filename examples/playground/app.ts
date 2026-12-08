import {
	type BlockNode,
	createParser,
	FEATURES,
	getParseStats,
	initMarkdown,
	type InlineNode,
	type MarkdownParser,
	type ParseOptions,
	type RuleSpec,
	type Span,
} from "../../packages/markdown/src";

type AnyNode = BlockNode | InlineNode;

declare global {
	interface Window {
		/** Set by the standalone build, which embeds the module. */
		markdownWasmBase64?: string;
	}
}

const PRESETS: Record<string, string> = {
	"Chat message": `hey **team** :) the *new* parser is live <@123456789>
-# posted from the lab

> quick recap for <#42>
> - __underline__, ~~strike~~ and ||spoilers|| all work
> - mentions: <@&7> @everyone </deploy site:9>

check https://fractura.org/docs/markdown_(beta). or [the source](https://fractura.org)
ship it at <t:1790000000:R> 🚀👍🏽 <:party:1234>`,
	"Nesting rules": `### -# a heading holding literal subtext syntax
-# ### subtext holding a literal heading
- # headings work inside list items
- > quotes stay text in list items
> quotes do not nest: > see?
**bold *italic* bold** and ***both***
**a stray * inside bold stays literal**
snake_case_names_stay_plain but _this_ is italic`,
	"Code and links": `inline \`code **not bold**\` and \`\` a \`tick\` inside \`\`
\`\`\`ts
// # not a heading
const answer: number = 42;
\`\`\`
[masked **link**](https://fractura.org) · <https://fractura.org/no-embed>
[https://looks-safe.com](https://elsewhere.com) is refused
[scripts](javascript:alert(1)) are refused too`,
	Lists: `1. first
2. second
   - nested bullet
     - deeper
3. third with \`code\`

- another list
* bullets can switch markers`,
	Tables: `| plan | seats | price |
|:-----|:-----:|------:|
| **free** | 10 | $0 |
| pro | 100 | \`$8\` |
| team \\| org | ∞ | [ask](https://fractura.org) |
rows end at a line without a pipe`,
	Emoji: "👋🏽 🇺🇸 👨‍👩‍👧 ©️ <a:dance:99>",
	"Worst cases": `${"**".repeat(200)} ${"[".repeat(200)} ${"`".repeat(200)} ${"<@".repeat(100)}
${"- ".repeat(40)}deep`,
};

const DEFAULT_RULES: RuleSpec[] = [
	{ name: "highlight", kind: "delimiter", delimiter: "==" },
	{ name: "ticket", kind: "inline", pattern: "#([A-Z]+)-(\\d+)" },
];

const BLOCK_TYPES = new Set(["paragraph", "heading", "subtext", "blockQuote", "list", "table", "empty"]);
const FORMAT_TYPES = new Set(["bold", "italic", "underline", "strikethrough", "spoiler"]);
const TIMESTAMP_STYLES: Record<string, Intl.DateTimeFormatOptions> = {
	t: { timeStyle: "short" },
	T: { timeStyle: "medium" },
	d: { dateStyle: "short" },
	D: { dateStyle: "long" },
	f: { dateStyle: "long", timeStyle: "short" },
	F: { dateStyle: "full", timeStyle: "short" },
	s: { dateStyle: "short", timeStyle: "short" },
	S: { dateStyle: "short", timeStyle: "medium" },
};

const element = <K extends keyof HTMLElementTagNameMap>(id: string) =>
	document.getElementById(id) as HTMLElementTagNameMap[K];

const source = element<"textarea">("source");
const rulesInput = element<"textarea">("rules");
const rulesError = element<"p">("rules-error");
const status = element<"p">("status");
const preview = element<"div">("view-preview");
const astView = element<"div">("view-ast");
const jsonView = element<"pre">("json");
const benchResult = element<"p">("bench-result");
const presetSelect = element<"select">("preset");
const positionsToggle = element<"input">("positions");
const inlineToggle = element<"input">("inline-only");
const featureBox = element<"div">("features");

let parser: MarkdownParser | null = null;
let lastBlocks: AnyNode[] = [];
let scheduled = 0;

const formatMs = (milliseconds: number) =>
	milliseconds < 1 ? `${(milliseconds * 1000).toFixed(0)} µs` : `${milliseconds.toFixed(milliseconds < 10 ? 2 : 1)} ms`;

const formatBytes = (length: number) =>
	length < 1024
		? `${length} ch`
		: length < 1024 * 1024
			? `${(length / 1024).toFixed(1)} K`
			: `${(length / 1048576).toFixed(2)} M`;

const setMetric = (id: string, text: string, milliseconds?: number) => {
	const metric = element<"b">(id);

	metric.textContent = text;
	metric.className = milliseconds === undefined ? "" : milliseconds < 1 ? "good" : milliseconds < 5 ? "warn" : "bad";
};

const readOptions = (): ParseOptions => {
	const features: ParseOptions["features"] = {};

	for (const input of featureBox.querySelectorAll<HTMLInputElement>("input[data-feature]")) {
		features[input.dataset.feature as (typeof FEATURES)[number]] = input.checked;
	}

	return { features, positions: positionsToggle.checked };
};

const run = (content: string) => {
	const options = readOptions();

	return inlineToggle.checked
		? [{ type: "paragraph", value: parser!.parseInline(content, options) } as BlockNode]
		: parser!.parse(content, options);
};

const countNodes = (nodes: readonly AnyNode[]): number => {
	let count = 0;

	for (const node of nodes) {
		count += 1;

		for (const children of childLists(node)) {
			count += countNodes(children);
		}
	}

	return count;
};

/** Child node arrays of a node, whatever its shape. */
const childLists = (node: AnyNode): AnyNode[][] => {
	const value = (node as { value?: unknown }).value;

	if (Array.isArray(value)) {
		return [value as AnyNode[]];
	}

	if (!value || typeof value !== "object") {
		return [];
	}

	const record = value as Record<string, unknown>;

	if (node.type === "list") {
		return record.items as AnyNode[][];
	}

	if (node.type === "table") {
		return [...(record.header as AnyNode[][]), ...(record.rows as AnyNode[][][]).flat()];
	}

	if (Array.isArray(record.content)) {
		return [record.content as AnyNode[]];
	}

	const nested = record.value as Record<string, unknown> | undefined;

	return nested && Array.isArray(nested.content) ? [nested.content as AnyNode[]] : [];
};

const safeHref = (url: string) => (/^(https?|steam):\/\//i.test(url) ? url : "#");

const renderInline = (nodes: readonly InlineNode[], parent: HTMLElement) => {
	for (const node of nodes) {
		parent.append(renderInlineNode(node));
	}
};

const tag = (name: string, className?: string, text?: string) => {
	const created = document.createElement(name);

	if (className) {
		created.className = className;
	}

	if (text !== undefined) {
		created.textContent = text;
	}

	return created;
};

const renderInlineNode = (node: InlineNode): Node => {
	switch (node.type) {
		case "text": {
			return document.createTextNode(node.value);
		}
		case "bold":
		case "italic":
		case "underline":
		case "strikethrough": {
			const wrapper = tag({ bold: "strong", italic: "em", underline: "u", strikethrough: "s" }[node.type]);

			renderInline(node.value, wrapper);

			return wrapper;
		}
		case "spoiler": {
			const spoiler = tag("span", "spoiler");
			const inner = tag("span");

			renderInline(node.value, inner);
			spoiler.append(inner);
			spoiler.addEventListener("click", () => spoiler.classList.add("revealed"));

			return spoiler;
		}
		case "code": {
			return tag("code", undefined, node.value);
		}
		case "codeBlock": {
			const block = tag("pre");

			if (node.value.lang) {
				block.append(tag("span", "lang", node.value.lang));
			}

			block.append(tag("code", undefined, node.value.content));

			return block;
		}
		case "link": {
			const anchor = tag("a") as HTMLAnchorElement;

			anchor.href = safeHref(node.value.value.url);
			anchor.target = "_blank";
			anchor.rel = "noopener noreferrer";

			if (node.value.type === "masked") {
				renderInline(node.value.value.content, anchor);
			} else {
				anchor.textContent = node.value.value.url;
			}

			return anchor;
		}
		case "mention": {
			const mention = node.value;
			const label =
				mention.type === "user"
					? `@user ${mention.value}`
					: mention.type === "role"
						? `@role ${mention.value}`
						: mention.type === "channel"
							? `#channel ${mention.value}`
							: mention.type === "command"
								? `/${mention.value.name}`
								: `@${mention.type}`;

			return tag("span", "chip", label);
		}
		case "emoji": {
			return node.value.type === "unicode"
				? tag("span", "emoji", node.value.value)
				: tag("span", "chip", `:${node.value.value.name}:${node.value.value.animated ? " (animated)" : ""}`);
		}
		case "timestamp": {
			const { timestamp, format } = node.value;
			const date = new Date(timestamp * 1000);
			const text =
				format === "R"
					? new Intl.RelativeTimeFormat(undefined, { numeric: "auto" }).format(
							Math.round((timestamp * 1000 - Date.now()) / 86_400_000),
							"day",
						)
					: new Intl.DateTimeFormat(undefined, TIMESTAMP_STYLES[format]).format(date);

			return tag("span", "timestamp", text);
		}
		case "image": {
			return tag("span", "chip", `image ${node.value.alt ? `"${node.value.alt}" ` : ""}${node.value.url}`);
		}
		case "custom": {
			const custom = tag("span", "custom-node");

			custom.title = `${node.value.rule} rule`;

			if (node.value.content) {
				renderInline(node.value.content, custom);
			} else {
				custom.textContent = node.value.captures[0] ?? "";
			}

			return custom;
		}
	}
};

const renderBlocks = (blocks: readonly BlockNode[], parent: HTMLElement) => {
	for (const block of blocks) {
		switch (block.type) {
			case "paragraph": {
				const paragraph = tag("div", "paragraph");

				renderInline(block.value, paragraph);
				parent.append(paragraph);
				break;
			}
			case "heading": {
				const heading = tag(`h${block.value.level}`);

				renderInline(block.value.content, heading);
				parent.append(heading);
				break;
			}
			case "subtext": {
				const subtext = tag("div", "subtext");

				renderInline(block.value, subtext);
				parent.append(subtext);
				break;
			}
			case "blockQuote": {
				const quote = tag("blockquote");

				renderBlocks(block.value, quote);
				parent.append(quote);
				break;
			}
			case "alert": {
				const alert = tag("blockquote", `alert alert-${block.value.kind}`);

				alert.append(tag("strong", undefined, block.value.kind.toUpperCase()));
				renderBlocks(block.value.content, alert);
				parent.append(alert);
				break;
			}
			case "list": {
				const list = tag(block.value.ordered ? "ol" : "ul") as HTMLOListElement;

				if (block.value.start !== null) {
					list.start = block.value.start;
				}

				for (const item of block.value.items) {
					const listItem = tag("li");

					renderBlocks(item, listItem);
					list.append(listItem);
				}

				parent.append(list);
				break;
			}
			case "table": {
				const table = tag("table");
				const addRow = (cells: readonly InlineNode[][], cellTag: "th" | "td") => {
					const row = tag("tr");

					block.value.align.forEach((align, column) => {
						const cell = tag(cellTag);

						cell.style.textAlign = align ?? "";
						renderInline(cells[column] ?? [], cell);
						row.append(cell);
					});

					table.append(row);
				};

				addRow(block.value.header, "th");

				for (const row of block.value.rows) {
					addRow(row, "td");
				}

				parent.append(table);
				break;
			}
			case "empty": {
				parent.append(tag("div", "empty"));
				break;
			}
			case "custom": {
				const custom = tag("div", "custom-node");

				custom.title = `${block.value.rule} rule`;

				if (block.value.content) {
					renderInline(block.value.content, custom);
				} else {
					custom.textContent = block.value.captures[0] ?? "";
				}

				parent.append(custom);
			}
		}
	}
};

const isJumbo = (blocks: readonly BlockNode[]) => {
	let emoji = 0;

	for (const block of blocks) {
		if (block.type !== "paragraph") {
			return false;
		}

		for (const node of block.value) {
			if (node.type === "emoji") {
				emoji++;
			} else if (node.type !== "text" || node.value.trim() !== "") {
				return false;
			}
		}
	}

	return emoji > 0 && emoji <= 10;
};

const describe = (node: AnyNode): string => {
	const value = (node as { value?: unknown }).value;

	switch (node.type) {
		case "text":
		case "code": {
			return JSON.stringify(value);
		}
		case "heading": {
			return `level ${(value as { level: number }).level}`;
		}
		case "table": {
			const table = value as { align: unknown[]; rows: unknown[] };

			return `${table.align.length} columns · ${table.rows.length} rows`;
		}
		case "list": {
			const list = value as { ordered: boolean; start: number | null; items: unknown[] };

			return `${list.ordered ? `ordered from ${list.start}` : "bullets"} · ${list.items.length} items`;
		}
		case "codeBlock": {
			const block = value as { lang: string | null; content: string };

			return `${block.lang ?? "no lang"} · ${JSON.stringify(block.content.slice(0, 40))}`;
		}
		case "link": {
			const link = value as { type: string; value: { url: string } };

			return `${link.type} → ${link.value.url}`;
		}
		case "mention":
		case "emoji": {
			return JSON.stringify(value);
		}
		case "timestamp": {
			return JSON.stringify(value);
		}
		case "custom": {
			const custom = value as { rule: string; captures: unknown };

			return `${custom.rule} ${JSON.stringify(custom.captures)}`;
		}
		default: {
			return "";
		}
	}
};

const kindClass = (type: string) => (BLOCK_TYPES.has(type) ? "block" : FORMAT_TYPES.has(type) ? "format" : "atom");

const selectSpan = (span: Span) => {
	source.focus();
	source.setSelectionRange(span.start, span.end);
};

const renderTree = (nodes: readonly AnyNode[], parent: HTMLElement, budget: { left: number }) => {
	const list = tag("ul");

	for (const node of nodes) {
		if (budget.left-- <= 0) {
			list.append(tag("li", "ast-detail", "… truncated (large tree)"));
			break;
		}

		const item = tag("li");
		const row = tag("div", "ast-row");
		const span = (node as { span?: Span }).span;

		row.tabIndex = 0;
		row.append(tag("span", `ast-type ${kindClass(node.type)}`, node.type), tag("span", "ast-detail", describe(node)));

		if (span) {
			row.append(tag("span", "ast-span", `${span.start}–${span.end}`));

			const select = () => selectSpan(span);

			row.addEventListener("click", select);
			row.addEventListener("keydown", (event) => {
				if (event.key === "Enter") {
					select();
				}
			});
		}

		item.append(row);

		for (const children of childLists(node)) {
			renderTree(children, item, budget);
		}

		list.append(item);
	}

	parent.append(list);
};

const refresh = () => {
	scheduled = 0;

	if (!parser) {
		return;
	}

	const content = source.value;
	let blocks: BlockNode[];
	const started = performance.now();

	try {
		blocks = run(content);
	} catch (error) {
		showError(error instanceof Error ? error.message : String(error));

		return;
	}

	status.hidden = true;

	const elapsed = performance.now() - started;
	const stats = getParseStats();

	lastBlocks = blocks;
	setMetric("metric-last", formatMs(elapsed), elapsed);
	setMetric("metric-p50", formatMs(stats.p50), stats.p50);
	setMetric("metric-p95", formatMs(stats.p95), stats.p95);
	setMetric("metric-p99", formatMs(stats.p99), stats.p99);
	setMetric("metric-nodes", countNodes(blocks).toLocaleString());
	setMetric("metric-size", formatBytes(content.length));

	preview.replaceChildren();
	preview.classList.toggle("jumbo", isJumbo(blocks));
	renderBlocks(blocks, preview);
	astView.replaceChildren();
	renderTree(blocks, astView, { left: 4000 });
	jsonView.textContent =
		content.length > 200_000 ? "Output too large to show; use Copy JSON." : JSON.stringify(blocks, null, 2);
};

const showError = (message: string) => {
	status.textContent = message;
	status.hidden = false;
};

const schedule = () => {
	if (!scheduled) {
		scheduled = requestAnimationFrame(refresh);
	}
};

const applyRules = () => {
	let rules: RuleSpec[] = [];

	try {
		const text = rulesInput.value.trim();

		rules = text ? (JSON.parse(text) as RuleSpec[]) : [];
		parser?.dispose();
		parser = createParser(Array.isArray(rules) ? rules : [rules]);
		rulesError.hidden = true;
	} catch (error) {
		rulesError.textContent = error instanceof Error ? error.message : String(error);
		rulesError.hidden = false;
		parser ??= createParser([]);
	}

	schedule();
};

const percentile = (sorted: number[], fraction: number) =>
	sorted[Math.min(sorted.length - 1, Math.ceil(fraction * sorted.length) - 1)]!;

const benchmark = () => {
	if (!parser) {
		return;
	}

	const content = source.value;
	const samples: number[] = [];
	const deadline = performance.now() + 1500;

	while (performance.now() < deadline && samples.length < 20_000) {
		const started = performance.now();

		run(content);
		samples.push(performance.now() - started);
	}

	samples.sort((left, right) => left - right);

	const mean = samples.reduce((sum, sample) => sum + sample, 0) / samples.length;
	const bytes = new TextEncoder().encode(content).length;

	benchResult.hidden = false;
	benchResult.textContent =
		`${samples.length.toLocaleString()} parses of ${formatBytes(content.length)} · ` +
		`p50 ${formatMs(percentile(samples, 0.5))} · p95 ${formatMs(percentile(samples, 0.95))} · ` +
		`p99 ${formatMs(percentile(samples, 0.99))} · max ${formatMs(samples[samples.length - 1]!)} · ` +
		`${(bytes / (mean / 1000) / 1048576).toFixed(0)} MB/s`;
};

const scaleTest = () => {
	if (!parser) {
		return;
	}

	const content = `${source.value}\n`.repeat(1000);
	const options = readOptions();
	let started = performance.now();
	const lazy = parser.parseLazy(content, options);
	const lazyElapsed = performance.now() - started;

	started = performance.now();

	const blocks = parser.parse(content, options);
	const eagerElapsed = performance.now() - started;

	benchResult.hidden = false;
	benchResult.textContent =
		`×1000 input: ${formatBytes(content.length)} → ${countNodes(blocks).toLocaleString()} nodes\n` +
		`parse ${formatMs(eagerElapsed)} (every node built) · parseLazy ${formatMs(lazyElapsed)} (${lazy.length.toLocaleString()} blocks, built when read)`;
};

const selectTab = (name: "preview" | "ast" | "json") => {
	for (const tab of ["preview", "ast", "json"] as const) {
		element<"button">(`tab-${tab}`).setAttribute("aria-selected", String(tab === name));
		element<"div">(`view-${tab}`).hidden = tab !== name;
	}

	try {
		localStorage.setItem("markdown-lab-tab", name);
	} catch {
		// Storage can be unavailable; the tab still switches.
	}
};

const loadWasm = async (): Promise<ArrayBuffer | string> => {
	const embedded = window.markdownWasmBase64;

	if (!embedded) {
		return "parser.wasm";
	}

	const binary = atob(embedded);
	const bytes = new Uint8Array(binary.length);

	for (let index = 0; index < binary.length; index++) {
		bytes[index] = binary.charCodeAt(index);
	}

	return bytes.buffer;
};

const setup = () => {
	for (const name of Object.keys(PRESETS)) {
		presetSelect.append(new Option(name, name));
	}

	for (const feature of FEATURES) {
		const label = tag("label");
		const input = tag("input") as HTMLInputElement;

		input.type = "checkbox";
		input.dataset.feature = feature;
		input.id = `feature-${feature}`;
		input.checked = true;
		label.append(input, feature);
		featureBox.append(label);
	}

	source.value = PRESETS["Chat message"]!;
	rulesInput.value = JSON.stringify(DEFAULT_RULES, null, 2);

	presetSelect.addEventListener("change", () => {
		source.value = PRESETS[presetSelect.value]!;
		schedule();
	});
	source.addEventListener("input", schedule);
	featureBox.addEventListener("change", schedule);
	positionsToggle.addEventListener("change", schedule);
	inlineToggle.addEventListener("change", schedule);
	rulesInput.addEventListener("change", applyRules);
	element<"button">("toggle-options").addEventListener("click", (event) => {
		const button = event.currentTarget as HTMLButtonElement;
		const options = element<"div">("options");

		options.hidden = !options.hidden;
		button.setAttribute("aria-pressed", String(!options.hidden));
	});
	element<"button">("bench").addEventListener("click", benchmark);
	element<"button">("scale").addEventListener("click", scaleTest);
	element<"button">("tab-preview").addEventListener("click", () => selectTab("preview"));
	element<"button">("tab-ast").addEventListener("click", () => selectTab("ast"));
	element<"button">("tab-json").addEventListener("click", () => selectTab("json"));
	element<"button">("copy-json").addEventListener("click", async (event) => {
		const button = event.currentTarget as HTMLButtonElement;

		try {
			await navigator.clipboard.writeText(JSON.stringify(lastBlocks, null, 2));
			button.textContent = "Copied";
		} catch {
			selectTab("json");
			getSelection()?.selectAllChildren(jsonView);
			button.textContent = "Selected";
		}

		setTimeout(() => (button.textContent = "Copy JSON"), 1500);
	});

	try {
		const tab = localStorage.getItem("markdown-lab-tab");

		if (tab === "ast" || tab === "json") {
			selectTab(tab);
		}
	} catch {
		// Storage can be unavailable; the default tab stays.
	}
};

setup();

loadWasm()
	.then((wasm) => initMarkdown(wasm))
	.then(applyRules)
	.catch((error: unknown) => {
		showError(
			typeof WebAssembly === "undefined"
				? "This browser can't run WebAssembly, which the parser needs."
				: `The parser failed to load: ${error instanceof Error ? error.message : String(error)}`,
		);
	});
