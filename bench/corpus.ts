/**
 * Deterministic benchmark corpora, shared by the native and JS benches.
 *
 *   bun bench/corpus.ts [--quick] [dir]
 *
 * Each corpus is one `.md` file; `manifest.tsv` lists name, group, file,
 * record count, UTF-8 bytes and content hash. Chat corpora hold one message
 * per record, separated by NUL.
 */
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const MANIFEST = "manifest.tsv";
const RECORD_SEPARATOR = "\0";
const GENERATOR_HASH = Bun.hash(readFileSync(import.meta.path)).toString(16);
const MB = 1_000_000;

export type CorpusGroup = "chat" | "document" | "dense" | "pathological";

export interface CorpusEntry {
	name: string;
	group: CorpusGroup;
	file: string;
	records: number;
	bytes: number;
	hash: string;
}

type Random = ReturnType<typeof createRandom>;

/** mulberry32 */
const createRandom = (seed: number) => {
	let state = seed >>> 0;

	const next = () => {
		state = (state + 0x6d2b79f5) >>> 0;

		let value = Math.imul(state ^ (state >>> 15), state | 1);

		value ^= value + Math.imul(value ^ (value >>> 7), value | 61);

		return ((value ^ (value >>> 14)) >>> 0) / 4294967296;
	};

	return {
		next,
		int: (min: number, max: number) => min + Math.floor(next() * (max - min + 1)),
		chance: (probability: number) => next() < probability,
		pick: <T>(items: readonly T[]): T => items[Math.floor(next() * items.length)]!,
	};
};

const weighted = <T>(entries: ReadonlyArray<readonly [number, T]>) => {
	const total = entries.reduce((sum, [weight]) => sum + weight, 0);

	return (random: Random): T => {
		let roll = random.next() * total;

		for (const [weight, value] of entries) {
			roll -= weight;

			if (roll < 0) {
				return value;
			}
		}

		return entries[entries.length - 1]![1];
	};
};

const WORDS = [
	"the a to and is it that i you we this for on with just so but not have be was are if what like do can get lol",
	"yeah ok no yes gonna think know really now time today tomorrow going work game server deploy build fixed bug",
	"merge release update check channel message thanks nice wait sure maybe probably actually someone anyone here",
	"there again still already later meeting call voice stream patch test prod staging config issue error logs",
	"query cache latency api docs please sorry idk tbh imo btw gg brb haha hmm oh wow cool great weird broken works",
	"done ready soon after before because about from into over every other some more most very much many new old",
	"big small first last next good bad right wrong same important quick slow fast easy hard v2 10 2026 3pm x86",
	"e.g. i'm don't can't it's that's",
]
	.join(" ")
	.split(" ");
const UNICODE_WORDS =
	"café naïve über jalapeño 日本語 привет こんにちは 中文 한국어 façade Ελληνικά עברית العربية".split(" ");
const EMOJI = "😀 😂 🙂 😭 🔥 👍 👍🏽 ❤️ 🎉 🤔 👀 ✅ ❌ 🚀 💀 🙏 😅 👨‍👩‍👧 🏳️‍🌈 🇺🇸 🇯🇵 #️⃣ ©️ ☕ 🧑🏽‍💻 👩‍🚀 ✨ 💯 🤷‍♂️ 🫠".split(" ");
const DOMAINS = [
	"example.com",
	"fractura.org",
	"github.com",
	"docs.rs",
	"en.wikipedia.org",
	"youtube.com",
	"npmjs.com",
	"crates.io",
];
const LANGS = ["", "ts", "js", "rust", "py", "sql", "json", "sh", "diff"];
const TIMESTAMP_FORMATS = ["t", "T", "d", "D", "f", "F", "R", "s", "S"];
const CODE_LINES = [
	'const {a} = await fetch{B}(url, { method: "POST" });',
	"if (*{a} && {b}_count > 0) { return {a}; }",
	"fn {a}(input: &str) -> Vec<{B}> { input.split('|').collect() }",
	"SELECT * FROM {a}s WHERE id = $1 AND deleted_at IS NULL;",
	"// TODO: handle __{a}__ and ~~{b}~~ here",
	"export const {a}_{b} = [**args, ...{b}];",
	'for {a} in range(10): print(f"{{{a}}}")',
	"  return {a}.map(({b}) => {b} * 2).filter(Boolean);",
	"{",
	"}",
	"$ bun run {a} --filter @fractura/{b}",
	"- {a}: {b}",
	"+ {a}: [{b}]({b}.ts)",
];

const word = (random: Random) => (random.chance(0.03) ? random.pick(UNICODE_WORDS) : random.pick(WORDS));

const words = (random: Random, min: number, max: number) => {
	const count = random.int(min, max);
	const parts: string[] = [];

	for (let index = 0; index < count; index++) {
		parts.push(word(random));
	}

	return parts.join(" ");
};

const identifier = (random: Random) => random.pick(WORDS).replace(/[^a-z0-9]/gi, "") || "value";

const snowflake = (random: Random) => {
	let id = String(random.int(1, 9));

	for (let index = 0, length = random.int(16, 18); index < length; index++) {
		id += random.int(0, 9);
	}

	return id;
};

const url = (random: Random) => {
	const segments: string[] = [];

	for (let index = 0, count = random.int(0, 4); index < count; index++) {
		segments.push(random.chance(0.2) ? `${identifier(random)}_${identifier(random)}` : identifier(random));
	}

	let path = segments.join("/");

	if (random.chance(0.1)) {
		path += `/${identifier(random)}_(${identifier(random)})`;
	}

	if (random.chance(0.2)) {
		path += `?q=${identifier(random)}&page=${random.int(1, 20)}`;
	}

	if (random.chance(0.1)) {
		path += `#${identifier(random)}`;
	}

	return `https://${random.pick(DOMAINS)}/${path}`;
};

const pickInlineConstruct = weighted<(random: Random) => string>([
	[14, (random) => random.pick(EMOJI)],
	[10, (random) => `<@${snowflake(random)}>`],
	[8, (random) => `**${words(random, 1, 4)}**`],
	[8, (random) => (random.chance(0.5) ? `*${words(random, 1, 4)}*` : `_${words(random, 1, 4)}_`)],
	[7, url],
	[
		6,
		(random) => `\`${identifier(random)}${random.chance(0.4) ? `(${identifier(random)}_${identifier(random)})` : ""}\``,
	],
	[5, (random) => `||${words(random, 1, 5)}||`],
	[5, (random) => `<${random.chance(0.2) ? "a" : ""}:${identifier(random)}:${snowflake(random)}>`],
	[4, (random) => `[${words(random, 1, 3)}](${url(random)})`],
	[3, (random) => `__${words(random, 1, 3)}__`],
	[3, (random) => `~~${words(random, 1, 3)}~~`],
	[2, (random) => `<#${snowflake(random)}>`],
	[2, (random) => `<@&${snowflake(random)}>`],
	[2, (random) => `<t:${random.int(1_600_000_000, 1_800_000_000)}:${random.pick(TIMESTAMP_FORMATS)}>`],
	[2, (random) => `**${words(random, 1, 2)} *${words(random, 1, 2)}* ${random.pick(EMOJI)}**`],
	[1, (random) => `||**${words(random, 1, 2)}** <@${snowflake(random)}>||`],
	[1, (random) => `<${url(random)}>`],
	[1, (random) => (random.chance(0.5) ? "@everyone" : "@here")],
	[1, (random) => `</${identifier(random)} ${identifier(random)}:${snowflake(random)}>`],
	[1, (random) => `\\*${identifier(random)}\\*`],
]);

const inlineConstruct = (random: Random) => pickInlineConstruct(random)(random);

const inlineText = (random: Random, targetLength: number, density: number) => {
	let text = "";

	while (text.length < targetLength) {
		if (text) {
			text += random.chance(0.06) ? random.pick([", ", ". ", "! ", "? ", "... "]) : " ";
		}

		text += random.chance(density) ? inlineConstruct(random) : word(random);
	}

	return text;
};

/** Cuts at a code point boundary so no surrogate pair is split. */
const clamp = (text: string, maxLength: number) => {
	if (text.length <= maxLength) {
		return text;
	}

	const code = text.charCodeAt(maxLength - 1);

	return text.slice(0, code >= 0xd800 && code <= 0xdbff ? maxLength - 1 : maxLength);
};

const listLines = (random: Random, count: number, density: number, maxDepth: number) => {
	const ordered = random.chance(0.3);
	const lines: string[] = [];
	let depth = 0;

	for (let index = 0; index < count; index++) {
		const bullet = ordered ? `${index + 1}.` : random.chance(0.85) ? "-" : "*";

		lines.push(`${"  ".repeat(depth)}${bullet} ${inlineText(random, random.int(8, 70), density)}`);
		depth = Math.max(0, Math.min(maxDepth, depth + random.pick([-1, 0, 0, 1])));
	}

	return lines.join("\n");
};

const codeBlock = (random: Random, lines: number) => {
	const body: string[] = [];

	for (let index = 0; index < lines; index++) {
		body.push(
			random
				.pick(CODE_LINES)
				.replaceAll("{a}", identifier(random))
				.replaceAll("{b}", identifier(random))
				.replaceAll("{B}", identifier(random).toUpperCase()),
		);
	}

	return `\`\`\`${random.pick(LANGS)}\n${body.join("\n")}\n\`\`\``;
};

const quoteLines = (random: Random, count: number, density: number) => {
	const lines: string[] = [];

	for (let index = 0; index < count; index++) {
		lines.push(`> ${inlineText(random, random.int(10, 90), density)}`);
	}

	return lines.join("\n");
};

const chatShort = (random: Random) => {
	const target = 10 + Math.floor(290 * random.next() ** 2.2);
	const density = random.chance(0.6) ? 0 : 0.05 + random.next() * 0.25;
	const shape = random.next();
	let message: string;

	if (shape < 0.72) {
		message = inlineText(random, target, density);
	} else if (shape < 0.84) {
		const lines: string[] = [];

		for (let remaining = target; remaining > 0; remaining -= 40) {
			lines.push(inlineText(random, random.int(5, 40), density));
		}

		message = lines.join(random.chance(0.3) ? "\n\n" : "\n");
	} else if (shape < 0.89) {
		message = random.chance(0.8)
			? `${quoteLines(random, Math.max(1, Math.round(target / 60)), density)}\n${inlineText(random, 20, density)}`
			: `>>> ${inlineText(random, target, density)}`;
	} else if (shape < 0.92) {
		message = listLines(random, random.int(2, 5), density, 1);
	} else if (shape < 0.95) {
		message = `${inlineText(random, random.int(5, 30), 0)}\n${codeBlock(random, random.int(1, 4))}`;
	} else if (shape < 0.98) {
		message = `${inlineText(random, target, density)}\n-# ${inlineText(random, 25, density)}`;
	} else {
		message = `${"#".repeat(random.int(1, 3))} ${words(random, 1, 4)}\n${inlineText(random, target, density)}`;
	}

	message = clamp(message, 300);

	return message.length >= 10 ? message : `${message} ${inlineText(random, 10, 0)}`;
};

const table = (random: Random, rows: number) => {
	const columns = random.int(2, 5);
	const cell = () =>
		random.chance(0.2) ? `\`${identifier(random)}\`` : random.chance(0.1) ? random.pick(EMOJI) : words(random, 1, 3);
	const row = () => `| ${Array.from({ length: columns }, cell).join(" | ")} |`;
	const lines = [row(), `|${" --- |".repeat(columns)}`];

	for (let index = 0; index < rows; index++) {
		lines.push(row());
	}

	return lines.join("\n");
};

const emojiSection = (random: Random) => {
	const lines: string[] = [];

	for (let line = 0, count = random.int(1, 4); line < count; line++) {
		const parts: string[] = [];

		for (let index = 0, length = random.int(8, 40); index < length; index++) {
			parts.push(
				random.chance(0.2)
					? `<${random.chance(0.3) ? "a" : ""}:${identifier(random)}:${snowflake(random)}>`
					: random.pick(EMOJI),
			);
		}

		lines.push(parts.join(random.chance(0.5) ? " " : ""));
	}

	return lines.join("\n");
};

const linkSection = (random: Random) => {
	const lines: string[] = [];

	for (let index = 0, count = random.int(2, 8); index < count; index++) {
		const link = random.pick([url(random), `<${url(random)}>`, `[${words(random, 1, 4)}](${url(random)})`]);

		lines.push(random.chance(0.6) ? `- ${link}` : `${words(random, 1, 5)}: ${link}`);
	}

	return lines.join("\n");
};

const pickDocumentSection = weighted<(random: Random) => string>([
	[30, (random) => inlineText(random, random.int(120, 900), 0.08)],
	[5, (random) => inlineText(random, random.int(300, 1500), 0)],
	[
		10,
		(random) =>
			`${"#".repeat(random.int(1, 3))} ${words(random, 2, 6)}\n${inlineText(random, random.int(80, 400), 0.08)}`,
	],
	[12, (random) => listLines(random, random.int(3, 14), 0.1, 3)],
	[8, (random) => quoteLines(random, random.int(1, 6), 0.1)],
	[10, (random) => codeBlock(random, random.int(3, 30))],
	[6, (random) => table(random, random.int(3, 12))],
	[5, emojiSection],
	[6, linkSection],
	[4, (random) => `-# ${inlineText(random, random.int(20, 120), 0.1)}`],
	[
		4,
		(random) =>
			`cc ${Array.from({ length: random.int(2, 8) }, () => `<@${snowflake(random)}>`).join(" ")} ${inlineText(random, 60, 0.1)}`,
	],
]);

const documentSection = (random: Random) => pickDocumentSection(random)(random);

const ALERT_MARKERS = ["NOTE", "TIP", "IMPORTANT", "WARNING", "CAUTION", "DANGER"];

/** Patch notes: document sections between images and alerts, the opt-in syntax announcements turn on. */
const announcement = (random: Random, targetBytes: number) => {
	const sections: string[] = [];
	let bytes = 0;

	while (bytes < targetBytes) {
		const roll = random.int(0, 9);
		const section =
			roll < 2
				? `![${words(random, 0, 5)}](attachment://${identifier(random)}.png)`
				: roll < 4
					? `> [!${random.pick(ALERT_MARKERS)}]\n${quoteLines(random, random.int(1, 4), 0.1)}`
					: documentSection(random);

		sections.push(section);
		bytes += Buffer.byteLength(section) + 2;
	}

	return sections.join("\n\n");
};

const chatLong = (random: Random) => {
	const target = random.int(1024, 4096);
	let message = documentSection(random);

	while (message.length < target) {
		message += `\n${random.chance(0.5) ? "\n" : ""}${documentSection(random)}`;
	}

	return clamp(message, 4096);
};

const document = (random: Random, targetBytes: number) => {
	const sections: string[] = [];
	let bytes = 0;

	while (bytes < targetBytes) {
		const section = documentSection(random);

		sections.push(section);
		bytes += Buffer.byteLength(section) + 2;
	}

	return sections.join("\n\n");
};

const DENSE_TOKENS: ReadonlyArray<(random: Random, short: string) => string> = [
	(_, short) => `**${short}**`,
	(_, short) => `*${short}*`,
	(_, short) => `_${short}_`,
	(_, short) => `__${short}__`,
	(_, short) => `~~${short}~~`,
	(_, short) => `||${short}||`,
	(_, short) => `\`${short}\``,
	(random) => `<@${random.int(1, 99999)}>`,
	(random) => `<#${random.int(1, 99999)}>`,
	(random) => `<@&${random.int(1, 99999)}>`,
	(random, short) => `<${random.chance(0.3) ? "a" : ""}:${short}:${random.int(1, 99999)}>`,
	(random) => random.pick(EMOJI),
	(random) => `<t:${random.int(1, 1_800_000_000)}:R>`,
	(_, short) => `[${short}](https://x.co/${short})`,
	(_, short) => `https://x.co/${short}`,
	(_, short) => `\\*${short}`,
	() => "@here",
	(_, short) => `**_${short}_**`,
	(_, short) => `||**${short}**||`,
	(_, short) => `__*${short}*__`,
];

const dense = (random: Random, targetBytes: number) => {
	const lines: string[] = [];
	let bytes = 0;

	while (bytes < targetBytes) {
		let line = random.pick(["", "", "", "> ", "- ", "# ", "-# ", "1. "]);

		for (let length = random.int(60, 140); line.length < length; ) {
			const short = String.fromCharCode(97 + random.int(0, 25)).repeat(random.int(1, 3));

			line += random.pick(DENSE_TOKENS)(random, short) + (random.chance(0.5) ? " " : "");
		}

		lines.push(line);
		bytes += Buffer.byteLength(line) + 1;
	}

	return lines.join("\n");
};

const repeatTo = (pattern: string, targetBytes: number) =>
	pattern.repeat(Math.ceil(targetBytes / Buffer.byteLength(pattern)));

const deepLists = (targetBytes: number) => {
	const lines: string[] = [];
	let bytes = 0;

	for (let index = 0; bytes < targetBytes; index++) {
		const line = `${"  ".repeat(index % 64)}- a`;

		lines.push(line);
		bytes += line.length + 1;
	}

	return lines.join("\n");
};

const deepInline = (targetBytes: number) => {
	const depth = Math.floor(targetBytes / 16);

	return `${"~~**__||".repeat(depth)}x${"||__**~~".repeat(depth)}`;
};

const PATHOLOGICAL: ReadonlyArray<readonly [string, (bytes: number) => string]> = [
	["unclosed-bold", (bytes) => repeatTo("**a ", bytes)],
	["stars", (bytes) => repeatTo("*", bytes)],
	["underscores", (bytes) => repeatTo("_", bytes)],
	["tildes", (bytes) => repeatTo("~", bytes)],
	["pipes", (bytes) => repeatTo("|", bytes)],
	["backticks", (bytes) => repeatTo("`", bytes)],
	["backtick-ladder", (bytes) => repeatTo("`` ` ``` ", bytes)],
	["open-brackets", (bytes) => repeatTo("[", bytes)],
	["bracket-paren", (bytes) => repeatTo("](", bytes)],
	["link-destinations", (bytes) => repeatTo("[a](https://x.com/(", bytes)],
	["angle-mentions", (bytes) => repeatTo("<@", bytes)],
	["autolink-starts", (bytes) => repeatTo("<https://", bytes)],
	["url-schemes", (bytes) => repeatTo("http://", bytes)],
	["long-word", (bytes) => repeatTo("a", bytes)],
	["escapes", (bytes) => repeatTo("\\", bytes)],
	["fences", (bytes) => repeatTo("```a", bytes)],
	["fence-lines", (bytes) => repeatTo("x ```\n", bytes)],
	["quote-lines", (bytes) => repeatTo("> a\n", bytes)],
	["list-nesting", (bytes) => repeatTo("- a\n  ", bytes)],
	["deep-lists", deepLists],
	["deep-inline", deepInline],
	["zwj-chains", (bytes) => repeatTo("👨\u200d", bytes)],
	["mixed", (bytes) => repeatTo("**a _b ~~c ||d `e [f](g <@1 ", bytes)],
	["newlines", (bytes) => repeatTo("\n", bytes)],
	["image-starts", (bytes) => repeatTo("![", bytes)],
	["image-sources", (bytes) => repeatTo("![a](", bytes)],
	["alert-lines", (bytes) => repeatTo("> [!NOTE] a\n", bytes)],
];

/** The quick corpus keeps every corpus name but is about a tenth of the size. */
const generateAll = (quick: boolean): Array<{ name: string; group: CorpusGroup; records: string[] }> => {
	const shortRandom = createRandom(0x5eed_0001);
	const longRandom = createRandom(0x5eed_0002);
	const documentRandom = createRandom(0x5eed_0003);
	const denseRandom = createRandom(0x5eed_0004);
	const smallBytes = quick ? MB / 10 : MB;
	const documents: Array<readonly [string, number]> = [
		["doc-10k", 10_000],
		["doc-100k", 100_000],
		["doc-1m", MB],
	];

	if (!quick) {
		documents.push(["doc-10m", 10 * MB]);
	}

	return [
		{
			name: "chat-short",
			group: "chat",
			records: Array.from({ length: quick ? 1000 : 5000 }, () => chatShort(shortRandom)),
		},
		{
			name: "chat-long",
			group: "chat",
			records: Array.from({ length: quick ? 200 : 1000 }, () => chatLong(longRandom)),
		},
		...documents.map(([name, bytes]) => ({
			name,
			group: "document" as const,
			records: [document(documentRandom, bytes)],
		})),
		{
			name: "announcement-100k",
			group: "document",
			records: [announcement(createRandom(0x5eed_0005), quick ? 10_000 : 100_000)],
		},
		{ name: "dense", group: "dense", records: [dense(denseRandom, smallBytes)] },
		...PATHOLOGICAL.map(([name, build]) => ({
			name: `path-${name}`,
			group: "pathological" as const,
			records: [build(smallBytes)],
		})),
	];
};

const generatorKey = (quick: boolean) => `${GENERATOR_HASH}-${quick ? "quick" : "full"}`;

export const corpusDir = (quick: boolean) => join(import.meta.dir, quick ? "results/corpus-quick" : "results/corpus");

export const readManifest = (dir: string): { generator: string; entries: CorpusEntry[] } | null => {
	const path = join(dir, MANIFEST);

	if (!existsSync(path)) {
		return null;
	}

	const lines = readFileSync(path, "utf8").split("\n");
	const generator = lines[0]?.match(/^# generator (\S+)/)?.[1] ?? "";
	const entries = lines
		.filter((line) => line && !line.startsWith("#"))
		.map((line) => {
			const [name, group, file, records, bytes, hash] = line.split("\t");

			return {
				name: name!,
				group: group as CorpusGroup,
				file: file!,
				records: Number(records),
				bytes: Number(bytes),
				hash: hash!,
			};
		});

	return { generator, entries };
};

export const generateCorpus = (quick: boolean, dir = corpusDir(quick)): CorpusEntry[] => {
	rmSync(dir, { recursive: true, force: true });
	mkdirSync(dir, { recursive: true });

	const entries = generateAll(quick).map(({ name, group, records }): CorpusEntry => {
		const content = Buffer.from(records.join(RECORD_SEPARATOR));
		const file = `${name}.md`;

		writeFileSync(join(dir, file), content);

		return { name, group, file, records: records.length, bytes: content.length, hash: Bun.hash(content).toString(16) };
	});
	const lines = [
		`# generator ${generatorKey(quick)}`,
		"# name\tgroup\tfile\trecords\tbytes\thash",
		...entries.map((entry) => [entry.name, entry.group, entry.file, entry.records, entry.bytes, entry.hash].join("\t")),
	];

	writeFileSync(join(dir, MANIFEST), `${lines.join("\n")}\n`);

	return entries;
};

/** Returns the manifest, regenerating the corpus when missing or produced by another generator version. */
export const ensureCorpus = (quick: boolean): CorpusEntry[] => {
	const dir = corpusDir(quick);
	const manifest = readManifest(dir);

	if (
		manifest?.generator === generatorKey(quick) &&
		manifest.entries.every((entry) => existsSync(join(dir, entry.file)))
	) {
		return manifest.entries;
	}

	return generateCorpus(quick, dir);
};

export const loadInputs = (entry: CorpusEntry, dir: string): string[] => {
	const content = readFileSync(join(dir, entry.file), "utf8");

	return entry.records > 1 ? content.split(RECORD_SEPARATOR) : [content];
};

/** Hash over every corpus file, so results from different corpora are never compared. */
export const corpusFingerprint = (entries: CorpusEntry[]) =>
	Bun.hash(entries.map((entry) => `${entry.name}:${entry.hash}`).join(",")).toString(16);

if (import.meta.main) {
	const started = performance.now();
	const quick = process.argv.includes("--quick");
	const entries = generateCorpus(
		quick,
		process.argv.slice(2).find((arg) => !arg.startsWith("--")),
	);

	for (const entry of entries) {
		console.log(
			`${entry.name.padEnd(24)} ${entry.group.padEnd(13)} ${String(entry.records).padStart(5)} records ${entry.bytes.toLocaleString("en-US").padStart(11)} bytes`,
		);
	}

	console.log(`generated in ${(performance.now() - started).toFixed(0)} ms`);
}
