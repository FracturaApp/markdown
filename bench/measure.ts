/** Sampling loop and latency statistics shared by the JS benches. Times are in microseconds. */

export interface Summary {
	samples: number;
	min: number;
	p50: number;
	p95: number;
	p99: number;
	max: number;
	mean: number;
	stddev: number;
	/** UTF-8 input megabytes (10^6) per second of measured time. */
	mbPerSec: number;
}

export interface Lane {
	data: Float64Array;
	length: number;
}

export interface Budget {
	budgetMs: number;
	warmupMs: number;
	minSamples: number;
}

/** A corpus slower than expected still stops after this many budgets. */
const OVERRUN = 10;
const MAX_SAMPLES = 2_000_000;

export const createLane = (): Lane => ({ data: new Float64Array(4096), length: 0 });

export const pushSample = (lane: Lane, micros: number) => {
	if (lane.length === lane.data.length) {
		const grown = new Float64Array(lane.data.length * 2);

		grown.set(lane.data);
		lane.data = grown;
	}

	lane.data[lane.length++] = micros;
};

/** Time since `started`, a `Bun.nanoseconds()` reading, in microseconds. */
export const elapsedMicros = (started: number) => (Bun.nanoseconds() - started) / 1000;

/**
 * Runs whole passes over `inputs`: warmup passes until `warmupMs` (at least
 * one unless it is 0), a full GC, then measured passes until `budgetMs` and
 * `minSamples`. `sample` does the timing and records only when `measure` is
 * set. Returns the number of measured passes.
 */
export const runPasses = (
	inputs: readonly string[],
	budget: Budget,
	sample: (input: string, measure: boolean) => void,
) => {
	if (budget.warmupMs > 0) {
		const warmupEnd = Bun.nanoseconds() + budget.warmupMs * 1e6;

		do {
			for (const input of inputs) {
				sample(input, false);
			}
		} while (Bun.nanoseconds() < warmupEnd);
	}

	Bun.gc(true);

	const started = Bun.nanoseconds();
	let passes = 0;

	for (;;) {
		for (const input of inputs) {
			sample(input, true);
		}

		passes++;

		const elapsedMs = (Bun.nanoseconds() - started) / 1e6;
		const samples = passes * inputs.length;

		if (
			(elapsedMs >= budget.budgetMs && samples >= budget.minSamples) ||
			elapsedMs >= budget.budgetMs * OVERRUN ||
			samples >= MAX_SAMPLES
		) {
			return passes;
		}
	}
};

/** `bytes` is the input size of every sample in the lane together. */
export const summarize = (lane: Lane, bytes: number): Summary => {
	const sorted = lane.data.slice(0, lane.length).sort();
	const count = sorted.length;
	let total = 0;

	for (const value of sorted) {
		total += value;
	}

	const mean = total / count;
	let squares = 0;

	for (const value of sorted) {
		squares += (value - mean) ** 2;
	}

	const percentile = (fraction: number) => sorted[Math.min(count, Math.max(1, Math.ceil(fraction * count))) - 1]!;

	return {
		samples: count,
		min: sorted[0]!,
		p50: percentile(0.5),
		p95: percentile(0.95),
		p99: percentile(0.99),
		max: sorted[count - 1]!,
		mean,
		stddev: Math.sqrt(squares / Math.max(1, count - 1)),
		mbPerSec: bytes / total,
	};
};

export const formatTime = (micros: number) => {
	if (micros < 1) {
		return `${(micros * 1000).toFixed(0)}ns`;
	}

	if (micros < 1000) {
		return `${micros.toFixed(2)}µs`;
	}

	if (micros < 1_000_000) {
		return `${(micros / 1000).toFixed(2)}ms`;
	}

	return `${(micros / 1_000_000).toFixed(2)}s`;
};
