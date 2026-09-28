//! State for one parse.

use crate::ast::{Document, RawNode, Span};
use crate::inline::Scratch;
use crate::input::Store;
use crate::options::Options;
use crate::rules::Rules;
use core::ops::Range;

/// Work allowance per input byte for scans that can revisit text (link
/// destinations, custom rules). Normal messages use a small fraction of it;
/// once it runs out those constructs stay literal, which keeps adversarial
/// input linear.
const FUEL_PER_BYTE: i64 = 8;
const FUEL_BASE: i64 = 1 << 16;

pub(crate) struct Session<'p> {
	pub rules: &'p Rules,
	pub options: Options,
	pub store: Store,
	pub nodes: Vec<RawNode>,
	pub spans: Vec<Span>,
	pub captures: Vec<Span>,
	pub fuel: i64,
	/// Boxed so taking a scratch out per inline range moves a pointer, not the whole struct.
	#[allow(clippy::vec_box)]
	pub scratch_pool: Vec<Box<Scratch>>,
	pub line_captures: Vec<Option<Range<usize>>>,
}

/// Parser state kept between parses so repeated parses reuse allocations.
#[derive(Default)]
pub(crate) struct Reusable {
	#[allow(clippy::vec_box)]
	pub scratch_pool: Vec<Box<Scratch>>,
	pub line_captures: Vec<Option<Range<usize>>>,
}

impl Session<'_> {
	#[inline(always)]
	pub(crate) fn push_node(&mut self, node: RawNode, span: Span) -> usize {
		if self.options.positions {
			self.spans.push(span);
		}

		self.nodes.push(node);
		self.nodes.len() - 1
	}

	#[inline(always)]
	pub(crate) fn set_span_end(&mut self, index: usize, end: usize) {
		if self.options.positions {
			self.spans[index].end = end as u32;
		}
	}
}

pub(crate) fn run(rules: &Rules, input: &str, options: &Options, doc: &mut Document) {
	let mut session = Session {
		rules,
		options: *options,
		store: core::mem::take(&mut doc.store),
		nodes: core::mem::take(&mut doc.nodes),
		spans: core::mem::take(&mut doc.spans),
		captures: core::mem::take(&mut doc.captures),
		fuel: FUEL_BASE + FUEL_PER_BYTE * input.len() as i64,
		scratch_pool: core::mem::take(&mut doc.reusable.scratch_pool),
		line_captures: core::mem::take(&mut doc.reusable.line_captures),
	};

	session.nodes.clear();
	session.spans.clear();
	session.captures.clear();
	// Roughly one node per 16 input bytes in formatting-heavy chat; growing
	// from a close guess avoids repeated copies on very large inputs.
	session.nodes.reserve(input.len() / 16);

	if options.positions {
		session.spans.reserve(input.len() / 16);
	}

	session.store.load(input);
	session.parse_document();

	doc.store = session.store;
	doc.nodes = session.nodes;
	doc.spans = session.spans;
	doc.captures = session.captures;
	doc.reusable.scratch_pool = session.scratch_pool;
	doc.reusable.line_captures = session.line_captures;

	if !std::sync::Arc::ptr_eq(&doc.rule_names, &rules.names) {
		doc.rule_names = rules.names.clone();
	}
}
