/** Rolling timings of recent parses (encode + parse + decode), for devtools and telemetry. */
const CAPACITY = 2048;

const durations = new Float64Array(CAPACITY);
const lengths = new Uint32Array(CAPACITY);
let recorded = 0;
let totalParses = 0;
let totalChars = 0;

export const recordParse = (milliseconds: number, inputLength: number) => {
	const slot = recorded % CAPACITY;

	durations[slot] = milliseconds;
	lengths[slot] = inputLength;
	recorded++;
	totalParses++;
	totalChars += inputLength;
};

export interface ParseStats {
	/** Parses since load (or the last reset). */
	totalParses: number;
	/** UTF-16 length of everything parsed. */
	totalChars: number;
	/** Parses the percentiles below are computed over (the most recent ones). */
	samples: number;
	p50: number;
	p95: number;
	p99: number;
	max: number;
	mean: number;
	/** Largest input among the samples. */
	maxInputLength: number;
}

const percentile = (sorted: Float64Array, fraction: number) =>
	sorted.length === 0 ? 0 : sorted[Math.min(sorted.length - 1, Math.ceil(fraction * sorted.length) - 1)]!;

/** Percentiles in milliseconds over the most recent parses. */
export const getParseStats = (): ParseStats => {
	const samples = Math.min(recorded, CAPACITY);
	const sorted = durations.slice(0, samples).sort();
	let sum = 0;
	let maxInputLength = 0;

	for (let index = 0; index < samples; index++) {
		sum += sorted[index]!;
		maxInputLength = Math.max(maxInputLength, lengths[index]!);
	}

	return {
		totalParses,
		totalChars,
		samples,
		p50: percentile(sorted, 0.5),
		p95: percentile(sorted, 0.95),
		p99: percentile(sorted, 0.99),
		max: samples === 0 ? 0 : sorted[samples - 1]!,
		mean: samples === 0 ? 0 : sum / samples,
		maxInputLength,
	};
};

export const resetParseStats = () => {
	recorded = 0;
	totalParses = 0;
	totalChars = 0;
};
