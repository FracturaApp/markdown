//! Adversarial input: random syntax soup must never panic or produce spans
//! outside the input, and known worst cases must scale linearly.

use fractura_markdown::{BinaryOutput, Features, NodeRef, OffsetUnit, Options, Parser};
use std::time::{Duration, Instant};

struct Rng(u64);

impl Rng {
	fn next(&mut self) -> u64 {
		self.0 ^= self.0 << 13;
		self.0 ^= self.0 >> 7;
		self.0 ^= self.0 << 17;
		self.0
	}

	fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
		items[(self.next() % items.len() as u64) as usize]
	}
}

const PIECES: &[&str] = &[
	"*",
	"**",
	"***",
	"_",
	"__",
	"~~",
	"~",
	"||",
	"|",
	"`",
	"``",
	"```",
	"\\",
	"[",
	"]",
	"(",
	")",
	"](",
	"<",
	">",
	"> ",
	">>> ",
	"# ",
	"## ",
	"-# ",
	"- ",
	"* ",
	"1. ",
	"  ",
	"\n",
	"\n\n",
	"\r\n",
	"\t",
	"a",
	"word",
	" ",
	"é",
	"😀",
	"👨‍👩‍👧",
	"©️",
	"<@1>",
	"<@&2>",
	"<#3>",
	"<:x:4>",
	"<a:y:5>",
	"<t:1700000000:R>",
	"</cmd sub:6>",
	"@everyone",
	"@here",
	"https://x.com/a_(b)",
	"<https://x.com>",
	"[t](https://x.com)",
	"steam://run",
	"http://",
	":",
	".",
	"!",
	"\u{a0}",
	"\u{3000}",
	"==",
	"|-|",
	"-|-",
	":-:|",
	"\\|",
	" | ",
	"![",
	"](attachment://x)",
	"> [!NOTE]",
	"> [!tip] ",
	"[!DANGER]",
];

fn soup(rng: &mut Rng, pieces: usize) -> String {
	(0..pieces).map(|_| rng.pick(PIECES)).collect()
}

fn check_spans(node: NodeRef<'_>, input: &str, parent: &core::ops::Range<usize>) {
	let span = node.source_range().expect("parsed with positions");

	assert!(span.start <= span.end && span.end <= input.len(), "span {span:?} outside input of {}", input.len());
	assert!(input.is_char_boundary(span.start) && input.is_char_boundary(span.end));
	assert!(parent.start <= span.start && span.end <= parent.end, "{span:?} escapes parent {parent:?}");

	for child in node.children() {
		check_spans(child, input, &span);
	}
}

fn fuzz_parser() -> Parser {
	let mut builder = Parser::builder();

	builder
		.spec(r#"[{"name": "mark", "kind": "delimiter", "delimiter": "=="}, {"name": "tag", "kind": "inline", "pattern": "\\{\\{(.+?)\\}\\}", "content": 1}]"#)
		.unwrap();
	builder.build()
}

#[test]
fn random_soup_never_panics_and_keeps_spans_inside_the_input() {
	let parser = fuzz_parser();
	let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
	let mut binary = BinaryOutput::default();

	for round in 0..4000 {
		let input = soup(&mut rng, 1 + (round % 80));
		let options = Options {
			inline_only: round % 7 == 0,
			max_inline_depth: 1 + (round % 40) as u16,
			positions: true,
			features: if round % 2 == 0 { Features::ALL } else { Features::DEFAULT },
			..Options::default()
		};
		let doc = parser.parse(&input, &options);
		let whole = 0..input.len();

		for block in doc.children() {
			check_spans(block, &input, &whole);
		}

		let _ = doc.to_json(&input, Some(OffsetUnit::Utf16));
		doc.encode_binary(&input, OffsetUnit::Utf16, true, &mut binary);
	}
}

#[test]
fn custom_rule_windows_end_on_char_boundaries() {
	let mut builder = Parser::builder();

	builder
		.spec(r#"{"name": "tag", "kind": "inline", "pattern": "\\{\\{(.+?)\\}\\}", "content": 1, "maxLength": 4}"#)
		.unwrap();

	let parser = builder.build();

	for input in ["{{😀}}", "{{é}}", "{😀", "{{\u{10FFFF}"] {
		let doc = parser.parse(input, &Options { positions: true, ..Options::default() });
		let whole = 0..input.len();

		for block in doc.children() {
			check_spans(block, input, &whole);
		}
	}
}

fn depth(node: NodeRef<'_>) -> usize {
	1 + node.children().map(depth).max().unwrap_or(0)
}

#[test]
fn self_nesting_custom_rules_stop_at_the_depth_limit() {
	let mut builder = Parser::builder();

	builder
		.spec(r#"{"name": "wrap", "kind": "inline", "pattern": "\\[\\[(.*)\\]\\]", "content": 1, "maxLength": 1024}"#)
		.unwrap();

	let parser = builder.build();
	let input = format!("{}x{}", "[[".repeat(200), "]]".repeat(200));
	let doc = parser.parse(&input, &Options::default());
	let deepest = doc.children().map(depth).max().unwrap_or(0);

	// Paragraph, the rule nodes the depth limit allows plus the innermost
	// one whose content stays text, and that text.
	assert!(deepest <= Options::default().max_inline_depth as usize + 3, "tree is {deepest} levels deep");
}

fn time_parse(parser: &Parser, input: &str) -> Duration {
	let started = Instant::now();
	let doc = parser.parse(input, &Options { features: Features::ALL, ..Options::default() });

	std::hint::black_box(doc.node_count());
	started.elapsed()
}

/// Parses `pattern` repeated to two sizes and fails if the larger one takes
/// disproportionately long (a quadratic scan shows up as ~16x). Sizes are
/// large enough that a quadratic pattern cannot stay under the noise floor.
fn assert_linear(name: &str, pattern: &str) {
	let parser = fuzz_parser();
	let small = pattern.repeat(100_000 / pattern.len() + 1);
	let large = pattern.repeat(400_000 / pattern.len() + 1);

	time_parse(&parser, &small);

	let best = |input: &str| (0..3).map(|_| time_parse(&parser, input)).min().unwrap();
	let (small_time, large_time) = (best(&small), best(&large));
	let ratio = large_time.as_secs_f64() / small_time.as_secs_f64().max(1e-7);

	assert!(
		ratio < 9.0 || large_time < Duration::from_millis(5),
		"{name}: 4x input took {ratio:.1}x as long ({small_time:?} -> {large_time:?})"
	);
}

#[test]
fn worst_cases_scale_linearly() {
	for (name, pattern) in [
		("unclosed bold", "**a "),
		("stars", "*"),
		("underscores", "_"),
		("alternating emphasis", "*_"),
		("tildes", "~"),
		("pipes", "|"),
		("backticks", "`"),
		("backtick ladder", "`` ` ``` "),
		("open brackets", "["),
		("bracket paren", "]("),
		("empty links", "[]("),
		("link text", "[a](b "),
		("unclosed destinations", "[a](https://x.com/("),
		("unclosed titles", "[a](https://x.com \""),
		("angle", "<@"),
		("autolink starts", "<https://"),
		("url schemes", "http://"),
		("long word", "a"),
		("escapes", "\\"),
		("fences", "```a"),
		("quote lines", "> a\n"),
		("list nesting", "- a\n  "),
		("indented items", " - a\n"),
		("headings", "# a\n"),
		("custom delimiters", "=="),
		("custom tags", "{{"),
		("zwj chains", "👨‍"),
		("mixed", "**a _b ~~c ||d `e [f](g <@1 "),
		("unclosed openers between pairs", "**a _b ~~c ||d "),
		("unclosed openers between links", "**a _b ~~c ||d [f](g <@1 "),
		(
			"chat message",
			"hey **bold** *it* <@123> ||sp|| `code` https://x.com/a_b 😀\n> quoted __u__\n- item\n- [l](https://x.com)\n",
		),
		("code per paragraph", "`a` b\n\n"),
		("fenced blocks", "```\ncode\n```\ntext\n"),
		("unclosed fence lines", "x ```\n"),
		("list items with code", "- `a` b\n"),
		("quotes with code", "> `a`\nb\n"),
		("headings with code", "# `a`\n"),
		("pipe lines", "a|b\n"),
		("spoiler lines", "||a||\n"),
		("tables", "a|b\n-|-\n1|2\n\n"),
		("table rows", "a|b\n-|-\n"),
		("escaped pipes", "\\|"),
		("image starts", "!["),
		("unclosed image alts", "![a"),
		("unclosed image sources", "![a](b"),
		("images in image sources", "![a]("),
		("images", "![a](attachment://x) "),
		("alert lines", "> [!NOTE] a\n"),
		("alerts", "> [!NOTE]\n> a\n\n"),
	] {
		assert_linear(name, pattern);
	}
}

/// A ratio check can't see this one: each unclosed title only scans a capped window, so growth looks
/// linear, but long space runs inside that window used to make every attempt quadratic.
#[test]
fn title_space_runs_stay_cheap() {
	let parser = fuzz_parser();
	let mut message = "[](h \"".repeat(100);

	message.push_str(&" ".repeat(4000 - message.len()));

	let elapsed = (0..3).map(|_| time_parse(&parser, &message)).min().unwrap();

	assert!(elapsed < Duration::from_millis(20), "4 KB of title space runs took {elapsed:?}");
}
