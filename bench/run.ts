/**
 * Markdown parser benchmarks over the corpus from `corpus.ts`: the native
 * parser (`cargo bench`), the WASM build through Bun, and the old
 * simple-markdown rules as the baseline.
 *
 *   bun bench/run.ts [--quick] [--save-baseline] [--compare [file]]
 *
 * Writes bench/results/latest.{json,md} and appends a line to
 * bench/results/history.jsonl. `--compare` checks p95s against
 * bench/baseline.json (or `file`) and exits 1 on a regression that
 * reproduces; `--save-baseline` then records this run as the new baseline.
 */
import { spawnSync } from "node:child_process";
import { appendFileSync, existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { cpus, loadavg, release, totalmem } from "node:os";
import { join, relative } from "node:path";

import { FEATURES, initMarkdown, parse } from "../packages/markdown/src";
import { decodeDocument } from "../packages/markdown/src/decode";
import { FLAG_POSITIONS, UNIT_UTF16 } from "../packages/markdown/src/parser";
import { corpusDir, type CorpusEntry, corpusFingerprint, type CorpusGroup, ensureCorpus, loadInputs } from "./corpus";
import {
	type Budget,
	createLane,
	elapsedMicros,
	formatTime,
	pushSample,
	runPasses,
	summarize,
	type Summary,
} from "./measure";

const ROOT = join(import.meta.dir, "..");
const RESULTS = join(import.meta.dir, "results");
const WASM_PATH = join(ROOT, "packages/markdown/dist/parser.wasm");
const BASELINE_PATH = join(import.meta.dir, "baseline.json");
const NATIVE_PATH = join(RESULTS, "native.json");

const args = process.argv.slice(2);
const quick = args.includes("--quick");

/** Quick runs sample for 40ms per mode, so load spikes move their p95s by up to a third. */
const REGRESSION_THRESHOLD = quick ? 0.4 : 0.15;
/** p95 changes smaller than this are timer and scheduler noise, whatever the ratio. */
const NOISE_FLOOR_MICROS = 1;
const STABLE_P95_SAMPLES = 50;
/** Modes checked by --compare; stage and encode-only splits stay in the reports as diagnostics. */
const TRACKED_MODES: Record<Engine, string[]> = {
	native: ["parse", "parse+encode", "parse+encode+pos"],
	wasm: ["e2e", "e2e+pos"],
	baseline: [],
};
const BASELINE_CONCURRENCY = Math.max(1, Math.min(6, cpus().length - 2));

const ALL_FEATURES = (1 << FEATURES.length) - 1;

const compareAt = args.indexOf("--compare");
const compareFile =
	compareAt === -1 ? null : args[compareAt + 1]?.startsWith("--") === false ? args[compareAt + 1]! : BASELINE_PATH;

const CONFIG = quick
	? {
			measure: { budgetMs: 40, warmupMs: 10, minSamples: 5 } satisfies Budget,
			baseline: {
				budgetMs: 150,
				warmupMs: 30,
				timeoutMs: 1000,
				groups: ["chat", "document", "dense"] as CorpusGroup[],
			},
		}
	: {
			measure: { budgetMs: 500, warmupMs: 100, minSamples: 10 } satisfies Budget,
			baseline: {
				budgetMs: 1000,
				warmupMs: 200,
				timeoutMs: 10_000,
				groups: ["chat", "document", "dense", "pathological"] as CorpusGroup[],
			},
		};

type Engine = "native" | "wasm" | "baseline";

interface Result {
	engine: Engine;
	corpus: string;
	group: CorpusGroup;
	mode: string;
	records: number;
	bytes: number;
	stats?: Summary;
	/** WASM stage split: copying the input in, the `fmd_parse` call, decoding the result to JS objects. */
	stages?: { write: Summary; wasm: Summary; decode: Summary };
	nodes?: number;
	binaryBytes?: number;
	timedOutAfterMs?: number;
	error?: string;
	skipped?: string;
}

interface Metric {
	p50: number;
	p95: number;
	p99: number;
	samples: number;
}

interface Snapshot {
	date: string;
	commit: string | null;
	dirty: boolean;
	cpu: string;
	corpus: string;
	metrics: Record<string, Metric>;
}

const command = (name: string, commandArgs: string[]) => {
	const result = spawnSync(name, commandArgs, { cwd: ROOT, encoding: "utf8" });

	return result.status === 0 ? result.stdout.trim() : null;
};

const describe = (entry: CorpusEntry) => ({
	corpus: entry.name,
	group: entry.group,
	records: entry.records,
	bytes: entry.bytes,
});

const metricKey = (result: Result) => `${result.engine}/${result.corpus}/${result.mode}`;

const tableRow = (label: string, mode: string, stats: Summary) =>
	[
		label.padEnd(24),
		mode.padEnd(17),
		String(stats.samples).padStart(8),
		...[stats.p50, stats.p95, stats.p99, stats.max, stats.mean, stats.stddev].map((value) =>
			formatTime(value).padStart(9),
		),
		stats.mbPerSec.toFixed(1).padStart(9),
	].join(" ");

const TABLE_HEADER = [
	"corpus".padEnd(24),
	"mode".padEnd(17),
	...["samples", "p50", "p95", "p99", "max", "mean", "stddev", "MB/s"].map((column, index) =>
		column.padStart(index === 0 ? 8 : 9),
	),
].join(" ");

const buildWasm = () => {
	if (command("cargo", ["--version"]) === null) {
		console.warn("cargo not found; benchmarking the existing packages/markdown/dist/parser.wasm");
	} else if (
		spawnSync(process.execPath, ["packages/markdown/scripts/build.ts", "--wasm-only"], { cwd: ROOT, stdio: "inherit" })
			.status !== 0
	) {
		console.warn("WASM build failed; benchmarking the existing packages/markdown/dist/parser.wasm");
	}

	if (!existsSync(WASM_PATH)) {
		throw new Error(`${WASM_PATH} is missing; build it with \`bun run build\``);
	}
};

interface NativeReport {
	target: string;
	timerOverheadNs: number;
	results: Array<
		Summary & {
			corpus: string;
			group: CorpusGroup;
			records: number;
			bytes: number;
			nodes: number;
			binaryBytes: number;
			mode: string;
		}
	>;
}

/** `only` limits the run to those corpora and writes to a separate file, leaving native.json complete. */
const runNative = (dir: string, only?: string[]): { meta: Omit<NativeReport, "results">; results: Result[] } | null => {
	// A prebuilt `cargo bench --no-run` binary lets machines without Rust run the native bench.
	const prebuilt = process.env.FMD_BENCH_NATIVE;

	if (!prebuilt && command("cargo", ["--version"]) === null) {
		console.warn("cargo not found; skipping the native benchmark");

		return null;
	}

	const out = only ? join(RESULTS, "native-confirm.json") : NATIVE_PATH;

	rmSync(out, { force: true });

	const [program, programArgs] = prebuilt
		? [prebuilt, ["--bench"]]
		: ["cargo", ["bench", "--bench", "parse", "-p", "fractura-markdown"]];
	const status = spawnSync(program, programArgs, {
		cwd: ROOT,
		stdio: "inherit",
		env: {
			...process.env,
			FMD_BENCH_CORPUS: dir,
			FMD_BENCH_OUT: out,
			FMD_BENCH_TIME_MS: String(CONFIG.measure.budgetMs),
			FMD_BENCH_WARMUP_MS: String(CONFIG.measure.warmupMs),
			...(only ? { FMD_BENCH_CORPORA: only.join(",") } : {}),
		},
	}).status;

	if (status !== 0 || !existsSync(out)) {
		console.warn("native benchmark failed; continuing without it");

		return null;
	}

	const report = JSON.parse(readFileSync(out, "utf8")) as NativeReport;
	const results = report.results.map(
		({ corpus, group, records, bytes, nodes, binaryBytes, mode, ...stats }): Result => ({
			engine: "native",
			corpus,
			group,
			mode,
			records,
			bytes,
			nodes,
			binaryBytes,
			stats,
		}),
	);

	return { meta: { target: report.target, timerOverheadNs: report.timerOverheadNs }, results };
};

interface RawExports {
	memory: WebAssembly.Memory;
	fmd_alloc(length: number): number;
	fmd_parser_new(rules: number, length: number): number;
	fmd_parse(parser: number, input: number, length: number, features: number, flags: number, limits: number): number;
	fmd_result_words(parser: number): number;
	fmd_result_words_len(parser: number): number;
	fmd_result_strings(parser: number): number;
	fmd_result_strings_len(parser: number): number;
}

/** A second instance driven through the raw exports, so each stage of a parse can be timed. */
const createStagedParser = async (bytes: Uint8Array, capacity: number) => {
	const { instance } = await WebAssembly.instantiate(bytes, {});
	const exports = instance.exports as unknown as RawExports;
	const handle = exports.fmd_parser_new(0, 0);
	const input = exports.fmd_alloc(capacity);
	const encoder = new TextEncoder();
	const decoder = new TextDecoder();

	/** Writes [write, wasm, decode] microseconds into `timings`. */
	return (content: string, positions: boolean, timings: Float64Array) => {
		const started = Bun.nanoseconds();
		const { written } = encoder.encodeInto(content, new Uint8Array(exports.memory.buffer, input, capacity));
		const encoded = Bun.nanoseconds();
		const status = exports.fmd_parse(
			handle,
			input,
			written,
			ALL_FEATURES,
			UNIT_UTF16 | (positions ? FLAG_POSITIONS : 0),
			0,
		);
		const parsed = Bun.nanoseconds();

		if (status !== 0) {
			throw new Error(`fmd_parse returned ${status}`);
		}

		const buffer = exports.memory.buffer;
		const words = new Uint32Array(buffer, exports.fmd_result_words(handle), exports.fmd_result_words_len(handle));
		const strings = decoder.decode(
			new Uint8Array(buffer, exports.fmd_result_strings(handle), exports.fmd_result_strings_len(handle)),
		);

		decodeDocument(words, strings, []);
		timings[0] = (encoded - started) / 1000;
		timings[1] = (parsed - encoded) / 1000;
		timings[2] = (Bun.nanoseconds() - parsed) / 1000;
	};
};

type StagedParser = Awaited<ReturnType<typeof createStagedParser>>;

const measureWasm = (entry: CorpusEntry, inputs: string[], staged: StagedParser): Result[] => {
	const results: Result[] = [];

	for (const positions of [false, true]) {
		const lane = createLane();
		const options = { positions };
		const passes = runPasses(inputs, CONFIG.measure, (input, measure) => {
			const started = Bun.nanoseconds();

			parse(input, options);

			if (measure) {
				pushSample(lane, elapsedMicros(started));
			}
		});

		results.push({
			engine: "wasm",
			...describe(entry),
			mode: positions ? "e2e+pos" : "e2e",
			stats: summarize(lane, passes * entry.bytes),
		});
	}

	for (const positions of [false, true]) {
		const lanes = [createLane(), createLane(), createLane(), createLane()] as const;
		const timings = new Float64Array(3);
		const passes = runPasses(inputs, CONFIG.measure, (input, measure) => {
			staged(input, positions, timings);

			if (measure) {
				pushSample(lanes[0], timings[0]!);
				pushSample(lanes[1], timings[1]!);
				pushSample(lanes[2], timings[2]!);
				pushSample(lanes[3], timings[0]! + timings[1]! + timings[2]!);
			}
		});
		const bytes = passes * entry.bytes;

		results.push({
			engine: "wasm",
			...describe(entry),
			mode: positions ? "stages+pos" : "stages",
			stats: summarize(lanes[3], bytes),
			stages: {
				write: summarize(lanes[0], bytes),
				wasm: summarize(lanes[1], bytes),
				decode: summarize(lanes[2], bytes),
			},
		});
	}

	return results;
};

const measureWasmCorpora = (entries: CorpusEntry[], dir: string, staged: StagedParser): Result[] => {
	const results: Result[] = [];

	console.log(
		`\nwasm: ${CONFIG.measure.budgetMs}ms per mode after ${CONFIG.measure.warmupMs}ms warmup\n\n${TABLE_HEADER}`,
	);

	for (const entry of entries) {
		Bun.gc(true);

		for (const result of measureWasm(entry, loadInputs(entry, dir), staged)) {
			results.push(result);
			console.log(tableRow(entry.name, result.mode, result.stats!));
		}
	}

	return results;
};

interface ChildOutcome {
	stats?: Summary;
	timedOutAfterMs?: number;
	error?: string;
}

const STARTUP_TIMEOUT_MS = 30_000;

/**
 * Runs bench/baseline.ts on one corpus. The first pass must finish within
 * the timeout; the child is killed otherwise.
 */
const runBaselineChild = async (dir: string, name: string, probeOnly: boolean): Promise<ChildOutcome> => {
	const { budgetMs, warmupMs, timeoutMs } = CONFIG.baseline;
	const child = Bun.spawn(
		[
			process.execPath,
			join(import.meta.dir, "baseline.ts"),
			dir,
			name,
			String(budgetMs),
			String(warmupMs),
			...(probeOnly ? ["--probe"] : []),
		],
		{ stdout: "pipe", stderr: "pipe" },
	);
	const outcome: ChildOutcome = {};
	let started = Bun.nanoseconds();
	let deadline: ReturnType<typeof setTimeout> | undefined;

	const arm = (milliseconds: number) => {
		clearTimeout(deadline);
		deadline = setTimeout(() => {
			outcome.timedOutAfterMs = Math.round(elapsedMicros(started) / 1000);
			child.kill("SIGKILL");
		}, milliseconds);
	};

	const handleLine = (line: string) => {
		if (line === "start") {
			started = Bun.nanoseconds();
			arm(timeoutMs);
		} else if (line.startsWith("probe ")) {
			arm(warmupMs + budgetMs + (2 * Number(line.slice(6))) / 1000 + 5000);
		} else if (line.startsWith("{")) {
			outcome.stats = JSON.parse(line) as Summary;
		}
	};

	arm(STARTUP_TIMEOUT_MS);

	const decoder = new TextDecoder();
	let pending = "";

	for await (const chunk of child.stdout) {
		pending += decoder.decode(chunk, { stream: true });

		for (let newline = pending.indexOf("\n"); newline !== -1; newline = pending.indexOf("\n")) {
			handleLine(pending.slice(0, newline));
			pending = pending.slice(newline + 1);
		}
	}

	const exitCode = await child.exited;

	clearTimeout(deadline);

	if (exitCode !== 0 && outcome.timedOutAfterMs === undefined) {
		const stderr = await new Response(child.stderr).text();

		outcome.error =
			stderr
				.split("\n")
				.find((line) => /Error\b/.test(line))
				?.trim() ?? `exit code ${exitCode}`;
	}

	return outcome;
};

const pool = async <T, R>(items: T[], limit: number, task: (item: T) => Promise<R>): Promise<R[]> => {
	const results = new Array<R>(items.length);
	let next = 0;

	await Promise.all(
		Array.from({ length: Math.min(limit, items.length) }, async () => {
			while (next < items.length) {
				const index = next++;

				results[index] = await task(items[index]!);
			}
		}),
	);

	return results;
};

/**
 * Every corpus first gets a single pass, run concurrently, to find the ones
 * that exceed the timeout; the rest are then measured one at a time.
 */
const runBaseline = async (entries: CorpusEntry[], dir: string): Promise<Result[]> => {
	const { groups, timeoutMs } = CONFIG.baseline;
	const targets = entries.filter((entry) => groups.includes(entry.group));

	console.log(
		`\nbaseline (simple-markdown): first pass over ${targets.length} corpora, ${BASELINE_CONCURRENCY} at a time, ${timeoutMs / 1000}s timeout`,
	);

	const probes = await pool(targets, BASELINE_CONCURRENCY, (entry) => runBaselineChild(dir, entry.name, true));
	const results: Result[] = entries
		.filter((entry) => !groups.includes(entry.group))
		.map((entry) => ({ engine: "baseline", ...describe(entry), mode: "parse", skipped: "not run in quick mode" }));

	console.log(TABLE_HEADER);

	for (const [index, entry] of targets.entries()) {
		const probe = probes[index]!;
		const outcome =
			probe.timedOutAfterMs !== undefined || probe.error ? probe : await runBaselineChild(dir, entry.name, false);
		const result: Result = { engine: "baseline", ...describe(entry), mode: "parse", ...outcome };

		results.push(result);

		if (outcome.stats) {
			console.log(tableRow(entry.name, "parse", outcome.stats));
		} else {
			console.log(
				`${entry.name.padEnd(24)} ${"parse".padEnd(17)} ${outcome.error ?? `timed out after ${outcome.timedOutAfterMs} ms`}`,
			);
		}
	}

	return results;
};

const environment = (entries: CorpusEntry[], wasmBytes: Uint8Array) => ({
	date: new Date().toISOString(),
	commit: command("git", ["rev-parse", "HEAD"]),
	branch: command("git", ["rev-parse", "--abbrev-ref", "HEAD"]),
	dirty: (command("git", ["status", "--porcelain", "--", "."]) ?? "") !== "",
	cpu: cpus()[0]?.model.trim() ?? "unknown",
	cores: cpus().length,
	memoryGb: Math.round(totalmem() / 2 ** 30),
	loadAverage: loadavg()[0]!,
	os: `${process.platform} ${release()} ${process.arch}`,
	bun: `${Bun.version} (${Bun.revision.slice(0, 9)})`,
	rustc: command("rustc", ["--version"]),
	wasm: { bytes: wasmBytes.length, hash: Bun.hash(wasmBytes).toString(16) },
	corpus: corpusFingerprint(entries),
	quick,
});

type Environment = ReturnType<typeof environment>;

const find = (results: Result[], engine: Engine, corpus: string, mode: string) =>
	results.find((result) => result.engine === engine && result.corpus === corpus && result.mode === mode);

const cell = (result: Result | undefined, pick: (stats: Summary) => number) =>
	result?.stats ? formatTime(pick(result.stats)) : "–";

const formatBytes = (bytes: number) =>
	bytes >= 1e6 ? `${(bytes / 1e6).toFixed(1)} MB` : bytes >= 1e3 ? `${(bytes / 1e3).toFixed(1)} kB` : `${bytes} B`;

const describeInput = (entry: CorpusEntry) =>
	entry.records > 1
		? `${entry.records} msgs, avg ${formatBytes(Math.round(entry.bytes / entry.records))}`
		: formatBytes(entry.bytes);

const speedup = (wasm: Result | undefined, baseline: Result | undefined) => {
	if (!wasm?.stats || !baseline) {
		return "–";
	}

	if (baseline.stats) {
		const ratio = baseline.stats.p50 / wasm.stats.p50;

		return `${ratio.toFixed(ratio < 10 ? 1 : 0)}×`;
	}

	if (baseline.timedOutAfterMs !== undefined) {
		return `>${((baseline.timedOutAfterMs * 1000) / wasm.stats.p50).toFixed(0)}×`;
	}

	return baseline.error ? "crashed" : "–";
};

const baselineCell = (baseline: Result | undefined) => {
	if (baseline?.stats) {
		return formatTime(baseline.stats.p50);
	}

	if (baseline?.timedOutAfterMs !== undefined) {
		return `timeout (${(baseline.timedOutAfterMs / 1000).toFixed(0)}s)`;
	}

	return baseline?.error ? "crashed" : "–";
};

const markdownTable = (header: string[], rows: string[][]) =>
	[
		`| ${header.join(" | ")} |`,
		`|${header.map((_, index) => (index === 0 ? " --- |" : " ---: |")).join("")}`,
		...rows.map((row) => `| ${row.join(" | ")} |`),
	].join("\n");

const summaryTable = (entries: CorpusEntry[], results: Result[]) =>
	markdownTable(
		[
			"corpus",
			"input",
			"native parse p50 / p95 / p99",
			"native +encode p95",
			"WASM parse() p50 / p95 / p99 / max",
			"WASM MB/s",
			"simple-markdown p50",
			"speedup (p50)",
		],
		entries.map((entry) => {
			const native = find(results, "native", entry.name, "parse");
			const encoded = find(results, "native", entry.name, "parse+encode");
			const wasm = find(results, "wasm", entry.name, "e2e");
			const baseline = find(results, "baseline", entry.name, "parse");

			return [
				entry.name,
				describeInput(entry),
				native?.stats
					? `${cell(native, (stats) => stats.p50)} / ${cell(native, (stats) => stats.p95)} / ${cell(native, (stats) => stats.p99)}`
					: "–",
				cell(encoded, (stats) => stats.p95),
				wasm?.stats
					? [wasm.stats.p50, wasm.stats.p95, wasm.stats.p99, wasm.stats.max].map(formatTime).join(" / ")
					: "–",
				wasm?.stats ? wasm.stats.mbPerSec.toFixed(1) : "–",
				baselineCell(baseline),
				speedup(wasm, baseline),
			];
		}),
	);

const breakdownTable = (entries: CorpusEntry[], results: Result[]) =>
	markdownTable(
		[
			"corpus",
			"native parse",
			"native encode",
			"native encode +pos",
			"WASM fmd_parse",
			"JS write",
			"JS decode",
			"decode share",
			"WASM / native",
			"parse()",
			"parse() +pos",
		],
		entries.map((entry) => {
			const mean = (engine: Engine, mode: string) => find(results, engine, entry.name, mode)?.stats?.mean;
			const nativeEncoded = mean("native", "parse+encode");
			const stages = find(results, "wasm", entry.name, "stages")?.stages;
			const time = (value: number | undefined) => (value === undefined ? "–" : formatTime(value));
			const stageTotal = stages ? stages.write.mean + stages.wasm.mean + stages.decode.mean : 0;

			return [
				entry.name,
				time(mean("native", "parse")),
				time(mean("native", "encode")),
				time(mean("native", "encode+pos")),
				time(stages?.wasm.mean),
				time(stages?.write.mean),
				time(stages?.decode.mean),
				stages ? `${((stages.decode.mean / stageTotal) * 100).toFixed(0)}%` : "–",
				stages && nativeEncoded !== undefined ? `${(stages.wasm.mean / nativeEncoded).toFixed(2)}×` : "–",
				time(mean("wasm", "e2e")),
				time(mean("wasm", "e2e+pos")),
			];
		}),
	);

const detailTable = (results: Result[]) =>
	markdownTable(
		["corpus", "mode", "samples", "p50", "p95", "p99", "max", "mean", "stddev", "MB/s"],
		results.map((result) => {
			if (!result.stats) {
				const status = result.skipped ?? result.error ?? `timed out after ${result.timedOutAfterMs} ms`;

				return [result.corpus, result.mode, "0", status, "", "", "", "", "", ""];
			}

			const { stats } = result;

			return [
				result.corpus,
				result.mode,
				String(stats.samples),
				...[stats.p50, stats.p95, stats.p99, stats.max, stats.mean, stats.stddev].map(formatTime),
				stats.mbPerSec.toFixed(1),
			];
		}),
	);

const stageTable = (results: Result[]) =>
	markdownTable(
		["corpus", "mode", "write p50 / p95", "fmd_parse p50 / p95", "decode p50 / p95"],
		results
			.filter((result) => result.stages)
			.map(({ corpus, mode, stages }) => [
				corpus,
				mode,
				...[stages!.write, stages!.wasm, stages!.decode].map(
					(stats) => `${formatTime(stats.p50)} / ${formatTime(stats.p95)}`,
				),
			]),
	);

const renderReport = (
	env: Environment,
	entries: CorpusEntry[],
	results: Result[],
	nativeMeta: { timerOverheadNs: number } | null,
) => {
	const byEngine = (engine: Engine) => results.filter((result) => result.engine === engine);

	return `# Markdown parser benchmark${quick ? " (quick)" : ""}

${env.date} · ${env.commit?.slice(0, 10) ?? "no commit"}${env.dirty ? " (dirty)" : ""} · ${env.cpu} × ${env.cores} · load ${env.loadAverage.toFixed(2)} · bun ${env.bun} · ${env.rustc ?? "no rustc"}

Latency is per message for chat corpora and per document otherwise. \`parse()\` is the public API: input copy, WASM parse and encode, JS decode. Native timings include ${nativeMeta ? `${nativeMeta.timerOverheadNs}ns` : "the"} timer overhead.
${env.loadAverage > env.cores / 2 ? `\n**Load average was ${env.loadAverage.toFixed(1)} on ${env.cores} cores when this run started; expect noisy tails.**\n` : ""}
## Summary

${summaryTable(entries, results)}

## Where the time goes (means)

${breakdownTable(entries, results)}

## Native

${detailTable(byEngine("native"))}

## WASM

${detailTable(byEngine("wasm"))}

${stageTable(byEngine("wasm"))}

## simple-markdown baseline

${detailTable(byEngine("baseline"))}
`;
};

const snapshot = (env: Environment, results: Result[]): Snapshot => {
	const metrics: Record<string, Metric> = {};
	const round = (value: number) => Math.round(value * 1000) / 1000;

	for (const result of results) {
		if (result.stats && TRACKED_MODES[result.engine].includes(result.mode)) {
			metrics[metricKey(result)] = {
				p50: round(result.stats.p50),
				p95: round(result.stats.p95),
				p99: round(result.stats.p99),
				samples: result.stats.samples,
			};
		}
	}

	return { date: env.date, commit: env.commit, dirty: env.dirty, cpu: env.cpu, corpus: env.corpus, metrics };
};

type BaselineFile = Partial<Record<"full" | "quick", Snapshot>>;

const readBaselineFile = (path: string): BaselineFile =>
	existsSync(path) ? (JSON.parse(readFileSync(path, "utf8")) as BaselineFile) : {};

interface Comparison {
	rows: string[][];
	regressed: string[];
	improved: number;
	missing: string[];
}

const slower = (now: number, then: number) =>
	now > then * (1 + REGRESSION_THRESHOLD) && now - then > NOISE_FLOOR_MICROS;

const diff = (current: Snapshot, reference: Snapshot): Comparison => {
	const comparison: Comparison = { rows: [], regressed: [], improved: 0, missing: [] };

	for (const [key, metric] of Object.entries(current.metrics)) {
		const before = reference.metrics[key];

		if (!before) {
			continue;
		}

		// With few samples p95 is close to the max, so one stall would fail the run; the median has to move too.
		const regressed =
			slower(metric.p95, before.p95) && (metric.samples >= STABLE_P95_SAMPLES || slower(metric.p50, before.p50));
		const improved = slower(before.p95, metric.p95);

		if (regressed || improved) {
			const change = ((metric.p95 / before.p95 - 1) * 100).toFixed(0);

			comparison.rows.push([
				key,
				formatTime(before.p95),
				formatTime(metric.p95),
				`${regressed ? "+" : ""}${change}%`,
				regressed ? "REGRESSED" : "improved",
			]);
		}

		if (regressed) {
			comparison.regressed.push(key);
		}

		if (improved) {
			comparison.improved++;
		}
	}

	comparison.missing = Object.keys(reference.metrics).filter((key) => !current.metrics[key]);

	return comparison;
};

const printComparison = (path: string, reference: Snapshot, current: Snapshot, comparison: Comparison) => {
	console.log(`\n## Compared with ${relative(process.cwd(), path)} (${quick ? "quick" : "full"})\n`);

	if (reference.cpu !== current.cpu) {
		console.warn(`warning: the baseline was recorded on ${reference.cpu}; this machine is ${current.cpu}`);
	}

	if (reference.corpus !== current.corpus) {
		console.warn("warning: the corpus changed since the baseline was recorded");
	}

	if (comparison.rows.length > 0) {
		console.log(markdownTable(["metric", "baseline p95", "p95", "change", ""], comparison.rows));
	}

	if (comparison.missing.length > 0) {
		const listed = comparison.missing.slice(0, 3).join(", ");

		console.warn(
			`\nwarning: ${comparison.missing.length} baseline metrics were not measured (${listed}${comparison.missing.length > 3 ? ", …" : ""})`,
		);
	}

	console.log(
		`\n${comparison.regressed.length} regressed, ${comparison.improved} improved beyond ${REGRESSION_THRESHOLD * 100}% and ${NOISE_FLOOR_MICROS}µs (baseline ${reference.commit?.slice(0, 10) ?? "?"} from ${reference.date})`,
	);
};

const main = async () => {
	const phases: string[] = [];
	let phaseStarted = performance.now();

	const endPhase = (name: string) => {
		phases.push(`${name} ${((performance.now() - phaseStarted) / 1000).toFixed(1)}s`);
		phaseStarted = performance.now();
	};

	buildWasm();
	endPhase("build");

	const entries = ensureCorpus(quick);
	const dir = corpusDir(quick);
	const wasmBytes = new Uint8Array(readFileSync(WASM_PATH));
	const env = environment(entries, wasmBytes);

	console.log(`corpus: ${entries.length} corpora in ${dir}${quick ? " (quick)" : ""}\n`);

	const native = runNative(dir);
	const results: Result[] = [...(native?.results ?? [])];

	endPhase("native");
	await initMarkdown(wasmBytes);

	const staged = await createStagedParser(wasmBytes, Math.max(...entries.map((entry) => entry.bytes)));

	results.push(...measureWasmCorpora(entries, dir, staged));
	endPhase("wasm");
	results.push(...(await runBaseline(entries, dir)));
	endPhase("baseline");

	const report = renderReport(env, entries, results, native?.meta ?? null);
	const current = snapshot(env, results);
	const config = { ...CONFIG, noiseFloorMicros: NOISE_FLOOR_MICROS, regressionThreshold: REGRESSION_THRESHOLD };

	writeFileSync(
		join(RESULTS, "latest.json"),
		`${JSON.stringify({ environment: env, config, native: native?.meta ?? null, corpus: entries, results }, null, "\t")}\n`,
	);
	writeFileSync(join(RESULTS, "latest.md"), report);
	appendFileSync(
		join(RESULTS, "history.jsonl"),
		`${JSON.stringify({ ...current, quick, metrics: Object.fromEntries(Object.entries(current.metrics).map(([key, metric]) => [key, [metric.p50, metric.p95, metric.p99]])) })}\n`,
	);

	console.log(
		`\n## Summary\n\n${summaryTable(entries, results)}\n\n## Where the time goes (means)\n\n${breakdownTable(entries, results)}`,
	);
	console.log(`\nwrote bench/results/latest.{json,md} (${phases.join(", ")})`);

	let passed = true;

	if (compareFile) {
		const reference = readBaselineFile(compareFile)[quick ? "quick" : "full"];

		if (!reference) {
			console.error(`No ${quick ? "quick" : "full"} baseline in ${compareFile}; record one with --save-baseline.`);
			process.exit(1);
		}

		let comparison = diff(current, reference);

		// A regression has to reproduce: the affected corpora are measured again and the better p95 counts.
		if (comparison.regressed.length > 0) {
			const corpora = [...new Set(comparison.regressed.map((key) => key.split("/")[1]!))];

			console.log(`\n${comparison.regressed.length} p95s look regressed; measuring ${corpora.join(", ")} again`);

			const retry = snapshot(env, [
				...(runNative(dir, corpora)?.results ?? []),
				...measureWasmCorpora(
					entries.filter((entry) => corpora.includes(entry.name)),
					dir,
					staged,
				),
			]);

			for (const [key, metric] of Object.entries(retry.metrics)) {
				if (metric.p95 < (current.metrics[key]?.p95 ?? Infinity)) {
					current.metrics[key] = metric;
				}
			}

			comparison = diff(current, reference);
		}

		printComparison(compareFile, reference, current, comparison);
		passed = comparison.regressed.length === 0;
	}

	if (args.includes("--save-baseline")) {
		const file = readBaselineFile(BASELINE_PATH);

		file[quick ? "quick" : "full"] = current;
		writeFileSync(
			BASELINE_PATH,
			`${JSON.stringify(file, null, "\t").replace(/\{\n\t+("p50"[^}]*)\n\t+\}/g, (_, body: string) => `{ ${body.replace(/\n\t+/g, " ")} }`)}\n`,
		);
		console.log(`saved the ${quick ? "quick" : "full"} baseline to bench/baseline.json`);
	}

	if (!passed) {
		process.exit(1);
	}
};

await main();
