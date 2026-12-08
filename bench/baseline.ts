/**
 * Times the old simple-markdown rules on one corpus. `run.ts` starts it as a
 * child process so a runaway parse can be killed.
 *
 *   bun bench/baseline.ts <corpus dir> <corpus> <budget ms> <warmup ms> [--probe]
 *
 * Prints `start`, then `probe <µs>` after one pass over the corpus (which
 * counts towards the warmup), then (without --probe) one JSON line with the
 * latency summary.
 */
import { referenceParse } from "../packages/markdown/tests/reference/simple-markdown-rules";
import { loadInputs, readManifest } from "./corpus";
import { createLane, elapsedMicros, pushSample, runPasses, summarize } from "./measure";

const OPTIONS = { allowList: true, allowHeading: true };

const [dir = "", name, budgetMs, warmupMs] = process.argv.slice(2);
const entry = readManifest(dir)?.entries.find((candidate) => candidate.name === name);

if (!entry) {
	throw new Error(`No corpus named ${name} in ${dir}`);
}

const inputs = loadInputs(entry, dir);

console.log("start");

const probeStarted = Bun.nanoseconds();

for (const input of inputs) {
	referenceParse(input, OPTIONS);
}

const probeMicros = elapsedMicros(probeStarted);

console.log(`probe ${probeMicros}`);

if (!process.argv.includes("--probe")) {
	const lane = createLane();
	const budget = {
		budgetMs: Number(budgetMs),
		warmupMs: Math.max(0, Number(warmupMs) - probeMicros / 1000),
		minSamples: 1,
	};
	const passes = runPasses(inputs, budget, (input, measure) => {
		const started = Bun.nanoseconds();

		referenceParse(input, OPTIONS);

		if (measure) {
			pushSample(lane, elapsedMicros(started));
		}
	});

	console.log(JSON.stringify(summarize(lane, passes * entry.bytes)));
}
