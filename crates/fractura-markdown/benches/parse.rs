//! Latency distributions over the shared corpus (`bun bench/corpus.ts`).
//!
//! cargo bench --bench parse [-- <corpus dir>]
//!
//! Environment: `FMD_BENCH_CORPUS` (corpus dir), `FMD_BENCH_OUT` (JSON path),
//! `FMD_BENCH_TIME_MS` / `FMD_BENCH_WARMUP_MS` (per corpus and mode) and
//! `FMD_BENCH_CORPORA` (comma-separated names to run).

use fractura_markdown::{BinaryOutput, Document, Features, OffsetUnit, Options, Parser};
use std::fmt::Write as _;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MIN_SAMPLES: usize = 10;
const MAX_SAMPLES: usize = 2_000_000;
/// A corpus whose iterations are slower than expected still stops after this many budgets.
const OVERRUN: u32 = 10;

struct Corpus {
	name: String,
	group: String,
	inputs: Vec<String>,
	bytes: usize,
}

#[derive(Clone, Copy)]
enum Mode {
	Parse,
	Encode,
	Positions,
}

impl Mode {
	const ALL: [Mode; 3] = [Mode::Parse, Mode::Encode, Mode::Positions];

	fn name(self) -> &'static str {
		match self {
			Mode::Parse => "parse",
			Mode::Encode => "parse+encode",
			Mode::Positions => "parse+encode+pos",
		}
	}
}

struct Stats {
	samples: usize,
	min: f64,
	p50: f64,
	p95: f64,
	p99: f64,
	max: f64,
	mean: f64,
	stddev: f64,
	mb_per_sec: f64,
}

/// Nanosecond samples in, microseconds out. `bytes` is what all samples processed together.
fn summarize(samples: &mut [u64], bytes: f64) -> Stats {
	samples.sort_unstable();

	let count = samples.len();
	let total: f64 = samples.iter().map(|&sample| sample as f64).sum();
	let mean = total / count as f64;
	let variance =
		samples.iter().map(|&sample| (sample as f64 - mean).powi(2)).sum::<f64>() / (count.max(2) - 1) as f64;
	let percentile =
		|fraction: f64| samples[((fraction * count as f64).ceil() as usize).clamp(1, count) - 1] as f64 / 1000.0;

	Stats {
		samples: count,
		min: samples[0] as f64 / 1000.0,
		p50: percentile(0.50),
		p95: percentile(0.95),
		p99: percentile(0.99),
		max: samples[count - 1] as f64 / 1000.0,
		mean: mean / 1000.0,
		stddev: variance.sqrt() / 1000.0,
		mb_per_sec: bytes / total * 1000.0,
	}
}

struct Samples {
	total: Vec<u64>,
	/// The `encode_binary` part of `total`; empty for [`Mode::Parse`].
	encode: Vec<u64>,
}

/// Every feature, opt-in ones included, as the WASM lane parses with.
fn all_features() -> Options {
	Options { features: Features::ALL, ..Options::default() }
}

fn measure(parser: &Parser, inputs: &[String], mode: Mode, budget: Duration, warmup: Duration) -> Samples {
	let options = all_features();
	let mut doc = Document::default();
	let mut binary = BinaryOutput::default();
	let mut run = |input: &str, samples: Option<&mut Samples>| {
		let started = Instant::now();

		parser.parse_into(input, &options, &mut doc);

		let encode_started = match mode {
			Mode::Parse => None,
			Mode::Encode | Mode::Positions => {
				let at = Instant::now();

				doc.encode_binary(input, OffsetUnit::Utf16, matches!(mode, Mode::Positions), &mut binary);
				Some(at)
			}
		};
		let finished = Instant::now();

		black_box(&mut doc);
		black_box(&mut binary);

		if let Some(samples) = samples {
			samples.total.push((finished - started).as_nanos() as u64);

			if let Some(at) = encode_started {
				samples.encode.push((finished - at).as_nanos() as u64);
			}
		}
	};
	let started = Instant::now();

	loop {
		for input in inputs {
			run(input, None);
		}

		if started.elapsed() >= warmup {
			break;
		}
	}

	let mut samples = Samples { total: Vec::new(), encode: Vec::new() };
	let started = Instant::now();

	loop {
		for input in inputs {
			run(input, Some(&mut samples));
		}

		let elapsed = started.elapsed();
		let count = samples.total.len();

		if (elapsed >= budget && count >= MIN_SAMPLES) || elapsed >= budget * OVERRUN || count >= MAX_SAMPLES {
			return samples;
		}
	}
}

/// Median cost of one `Instant::now()` + `elapsed()` pair, included in every sample.
fn timer_overhead() -> u64 {
	let mut samples: Vec<u64> = (0..10_000)
		.map(|_| {
			let started = Instant::now();

			black_box(started.elapsed().as_nanos() as u64)
		})
		.collect();

	samples.sort_unstable();
	samples[samples.len() / 2]
}

fn env_ms(name: &str, default: u64) -> Duration {
	Duration::from_millis(std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(default))
}

fn load_corpora(dir: &Path, only: Option<&[String]>) -> Vec<Corpus> {
	let manifest = std::fs::read_to_string(dir.join("manifest.tsv"))
		.unwrap_or_else(|_| panic!("no corpus at {}; run `bun bench/corpus.ts` first", dir.display()));

	manifest
		.lines()
		.filter(|line| !line.is_empty() && !line.starts_with('#'))
		.filter_map(|line| {
			let columns: Vec<&str> = line.split('\t').collect();
			let [name, group, file, records, ..] = columns[..] else {
				panic!("malformed manifest line: {line}");
			};

			if only.is_some_and(|only| !only.iter().any(|wanted| wanted == name)) {
				return None;
			}

			let content = std::fs::read_to_string(dir.join(file)).unwrap_or_else(|error| panic!("{file}: {error}"));
			let inputs: Vec<String> =
				if records == "1" { vec![content] } else { content.split('\0').map(str::to_owned).collect() };

			Some(Corpus {
				name: name.to_owned(),
				group: group.to_owned(),
				bytes: inputs.iter().map(String::len).sum(),
				inputs,
			})
		})
		.collect()
}

fn format_time(micros: f64) -> String {
	match micros {
		value if value < 1.0 => format!("{:.0}ns", value * 1000.0),
		value if value < 1000.0 => format!("{value:.2}µs"),
		value if value < 1_000_000.0 => format!("{:.2}ms", value / 1000.0),
		value => format!("{:.2}s", value / 1_000_000.0),
	}
}

fn main() {
	let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
	let corpus_dir = std::env::args()
		.skip(1)
		.find(|arg| !arg.starts_with('-'))
		.or_else(|| std::env::var("FMD_BENCH_CORPUS").ok())
		.map_or_else(|| manifest_dir.join("../../bench/results/corpus"), PathBuf::from);
	let out = std::env::var("FMD_BENCH_OUT")
		.map_or_else(|_| manifest_dir.join("../../bench/results/native.json"), PathBuf::from);
	let budget = env_ms("FMD_BENCH_TIME_MS", 1000);
	let warmup = env_ms("FMD_BENCH_WARMUP_MS", 200);
	let only: Option<Vec<String>> = std::env::var("FMD_BENCH_CORPORA")
		.ok()
		.map(|names| names.split(',').map(|name| name.trim().to_owned()).collect());
	let corpora = load_corpora(&corpus_dir, only.as_deref());
	let parser = Parser::new();
	let overhead = timer_overhead();
	let mut json = String::new();

	println!(
		"native: {} corpora, {budget:?} per mode after {warmup:?} warmup, timer overhead {overhead}ns (included)\n",
		corpora.len()
	);
	println!(
		"{:<24} {:<17} {:>8} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9}",
		"corpus", "mode", "samples", "p50", "p95", "p99", "max", "mean", "stddev", "MB/s"
	);

	write!(
		json,
		"{{\n\"timeUnit\": \"us\",\n\"target\": \"{}-{}\",\n\"budgetMs\": {},\n\"warmupMs\": {},\n\"timerOverheadNs\": {overhead},\n\"results\": [",
		std::env::consts::ARCH,
		std::env::consts::OS,
		budget.as_millis(),
		warmup.as_millis()
	)
	.unwrap();

	let mut first = true;

	for corpus in &corpora {
		let mut doc = Document::default();
		let mut binary = BinaryOutput::default();
		let mut nodes = 0;
		let mut binary_bytes = 0;

		for input in &corpus.inputs {
			parser.parse_into(input, &all_features(), &mut doc);
			doc.encode_binary(input, OffsetUnit::Utf16, false, &mut binary);
			nodes += doc.node_count();
			binary_bytes += binary.words.len() * 4 + binary.strings.len();
		}

		for mode in Mode::ALL {
			let samples = measure(&parser, &corpus.inputs, mode, budget, warmup);
			let passes = samples.total.len() / corpus.inputs.len();
			let encode_name = if matches!(mode, Mode::Positions) { "encode+pos" } else { "encode" };

			for (name, mut lane) in [(mode.name(), samples.total), (encode_name, samples.encode)] {
				if lane.is_empty() {
					continue;
				}

				let stats = summarize(&mut lane, (corpus.bytes * passes) as f64);

				println!(
					"{:<24} {:<17} {:>8} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9.1}",
					corpus.name,
					name,
					stats.samples,
					format_time(stats.p50),
					format_time(stats.p95),
					format_time(stats.p99),
					format_time(stats.max),
					format_time(stats.mean),
					format_time(stats.stddev),
					stats.mb_per_sec
				);

				write!(
					json,
					"{}\n{{\"corpus\": \"{}\", \"group\": \"{}\", \"records\": {}, \"bytes\": {}, \"nodes\": {nodes}, \"binaryBytes\": {binary_bytes}, \"mode\": \"{name}\", \"samples\": {}, \"min\": {:.4}, \"p50\": {:.4}, \"p95\": {:.4}, \"p99\": {:.4}, \"max\": {:.4}, \"mean\": {:.4}, \"stddev\": {:.4}, \"mbPerSec\": {:.2}}}",
					if first { "" } else { "," },
					corpus.name,
					corpus.group,
					corpus.inputs.len(),
					corpus.bytes,
					stats.samples,
					stats.min,
					stats.p50,
					stats.p95,
					stats.p99,
					stats.max,
					stats.mean,
					stats.stddev,
					stats.mb_per_sec
				)
				.unwrap();
				first = false;
			}
		}
	}

	json.push_str("\n]\n}\n");

	if let Some(parent) = out.parent() {
		std::fs::create_dir_all(parent).unwrap();
	}

	std::fs::write(&out, json).unwrap_or_else(|error| panic!("{}: {error}", out.display()));
	println!("\nwrote {}", out.display());
}
