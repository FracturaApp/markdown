//! Output encoders.
//!
//! Both encoders produce the same tree: `{type, value}` nodes, adjacent text
//! merged, optional source positions.
//!
//! The binary format feeds the JS decoder. It is a `u32` word stream plus a
//! UTF-8 string table; string references are `(offset, length)` pairs in the
//! chosen offset unit, so JS decodes the table once and slices it.
//!
//! ```text
//! header   MAGIC, flags (bit 0: positions), block index offset, top-level count
//! index    after the nodes: the word offset of each top-level block
//! node     tag | aux << 8 | flags << 24, [start, end, innerStart, innerEnd], payload
//! string   offset, length            (offset NO_STRING when absent)
//! image    url string, then alt string
//! alert    the kind in aux, then a list of blocks
//! numbers  timestamps as negative flag, low word, high word; list starts as one word
//! list     count, then that many nodes
//! table    alignment string (`l`, `c`, `r` or `-` per column), then a list of
//!          rows (header first); each row is a list of cells, each cell a list
//!          of nodes, and neither has a tag word of its own
//! ```

use crate::ast::{
	Document, EMOJI_UNICODE, FLAG_ANIMATED, FLAG_HAS_CONTENT, FLAG_HAS_LANG, FLAG_ORDERED, LinkKind, MentionKind,
	NodeKind, RawNode, Span, alert_kind, link_kind, mention_kind,
};
use crate::chars::utf16_len;
use crate::json::write_string;

pub const BINARY_MAGIC: u32 = 0x464D_4432;
pub const NO_STRING: u32 = u32::MAX;

/// Unit for positions and binary string offsets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OffsetUnit {
	/// UTF-8 bytes (Rust, C).
	Bytes,
	/// UTF-16 code units (JavaScript, Java, C#).
	Utf16,
	/// Unicode scalar values (Python).
	Chars,
}

/// Converts raw input byte offsets to another unit, counting from whichever
/// is closer: the 64-byte block checkpoint or the last answer. Encoders ask
/// for offsets in near-document order, so separate cursors for starts and
/// ends usually sit just behind the next request.
struct Offsets<'a> {
	input: &'a [u8],
	unit: OffsetUnit,
	checkpoints: Vec<u32>,
	cursors: [core::cell::Cell<(usize, u32)>; 2],
}

const START: usize = 0;
const END: usize = 1;

const BLOCK: usize = 64;

impl<'a> Offsets<'a> {
	fn new(input: &'a str, unit: OffsetUnit, needed: bool) -> Offsets<'a> {
		let input = input.as_bytes();
		let unit = if !needed || input.is_ascii() { OffsetUnit::Bytes } else { unit };
		let mut checkpoints = Vec::new();

		if unit != OffsetUnit::Bytes {
			let mut total = 0u32;

			checkpoints.reserve(input.len() / BLOCK + 1);

			for block in input.chunks(BLOCK) {
				checkpoints.push(total);
				total += count_units(block, unit);
			}

			checkpoints.push(total);
		}

		Offsets { input, unit, checkpoints, cursors: Default::default() }
	}

	fn convert(&self, byte: usize, cursor: usize) -> u32 {
		if self.unit == OffsetUnit::Bytes {
			return byte as u32;
		}

		let block = byte / BLOCK;
		let (from, units) = self.cursors[cursor].get();
		let (from, units) = if from <= byte && from >= block * BLOCK {
			(from, units)
		} else {
			(block * BLOCK, self.checkpoints[block])
		};
		let converted = units + count_units(&self.input[from..byte], self.unit);

		self.cursors[cursor].set((byte, converted));
		converted
	}
}

fn count_units(bytes: &[u8], unit: OffsetUnit) -> u32 {
	match unit {
		OffsetUnit::Bytes => bytes.len() as u32,
		OffsetUnit::Utf16 => utf16_len(bytes) as u32,
		OffsetUnit::Chars => bytes.iter().filter(|&&byte| byte & 0xC0 != 0x80).count() as u32,
	}
}

fn string_units(text: &str, unit: OffsetUnit) -> u32 {
	match unit {
		OffsetUnit::Bytes => text.len() as u32,
		OffsetUnit::Utf16 => utf16_len(text.as_bytes()) as u32,
		OffsetUnit::Chars => text.chars().count() as u32,
	}
}

/// Direct children of `parent` (or of the document for `None`), with runs of
/// adjacent text nodes grouped so they encode as one: `(first, end)` ranges.
struct Groups<'a> {
	nodes: &'a [RawNode],
	index: usize,
	end: usize,
}

fn child_groups(doc: &Document, parent: Option<usize>) -> Groups<'_> {
	let (index, end) = match parent {
		Some(parent) => (parent + 1, parent + doc.nodes[parent].subtree as usize),
		None => (0, doc.nodes.len()),
	};

	Groups { nodes: &doc.nodes, index, end }
}

impl Iterator for Groups<'_> {
	type Item = (usize, usize);

	fn next(&mut self) -> Option<(usize, usize)> {
		if self.index >= self.end {
			return None;
		}

		let first = self.index;

		self.index += self.nodes[first].subtree as usize;

		if self.nodes[first].kind == NodeKind::Text {
			while self.index < self.end && self.nodes[self.index].kind == NodeKind::Text {
				self.index += 1;
			}
		}

		Some((first, self.index))
	}
}

/// Children of a node whose children never merge: list items, table rows and cells.
fn list_items(doc: &Document, list: usize) -> impl Iterator<Item = usize> + '_ {
	child_groups(doc, Some(list)).map(|(item, _)| item)
}

fn parse_integer(text: &str) -> i64 {
	text.parse().unwrap_or(0)
}

impl Document {
	/// The tree as JSON. With `positions`, every node carries
	/// `"span": {"start", "end", "innerStart", "innerEnd"}` in that unit.
	pub fn to_json(&self, input: &str, positions: Option<OffsetUnit>) -> String {
		let offsets = positions.map(|unit| Offsets::new(input, unit, true));
		let mut out = String::with_capacity(input.len() * 2 + 16);

		self.json_nodes(&mut out, None, offsets.as_ref());
		out
	}

	fn json_nodes(&self, out: &mut String, parent: Option<usize>, offsets: Option<&Offsets>) {
		out.push('[');

		for (index, (first, end)) in child_groups(self, parent).enumerate() {
			if index > 0 {
				out.push(',');
			}

			self.json_node(out, first, end, offsets);
		}

		out.push(']');
	}

	fn json_cells(&self, out: &mut String, row: usize, offsets: Option<&Offsets>) {
		out.push('[');

		for (index, cell) in list_items(self, row).enumerate() {
			if index > 0 {
				out.push(',');
			}

			self.json_nodes(out, Some(cell), offsets);
		}

		out.push(']');
	}

	/// Source and content ranges of a node, or of a run of merged text nodes
	/// from `first` to `last`, in the raw input.
	fn node_ranges(&self, first: usize, last: usize) -> (core::ops::Range<usize>, core::ops::Range<usize>) {
		let span = Span { start: self.span_of(first).start, end: self.span_of(last).end };
		let inner = Span { start: self.nodes[first].inner.start, end: self.nodes[last].inner.end };

		(self.store.resolve_range(span), self.store.resolve_range(inner))
	}

	fn json_span(&self, out: &mut String, first: usize, last: usize, offsets: Option<&Offsets>) {
		let Some(offsets) = offsets else {
			return;
		};
		let (span, inner) = self.node_ranges(first, last);

		out.push_str(&format!(
			",\"span\":{{\"start\":{},\"end\":{},\"innerStart\":{},\"innerEnd\":{}}}",
			offsets.convert(span.start, START),
			offsets.convert(span.end, END),
			offsets.convert(inner.start, START),
			offsets.convert(inner.end, END)
		));
	}

	fn json_node(&self, out: &mut String, first: usize, end: usize, offsets: Option<&Offsets>) {
		let node = &self.nodes[first];
		let text = |span: Span| self.text(span);

		out.push_str("{\"type\":");
		write_string(out, node.kind.name());

		match node.kind {
			NodeKind::Text => {
				out.push_str(",\"value\":");

				let merged: String = (first..end).map(|index| text(self.nodes[index].inner)).collect();

				write_string(out, &merged);
				self.json_span(out, first, end - 1, offsets);
				out.push('}');
				return;
			}
			NodeKind::Bold
			| NodeKind::Italic
			| NodeKind::Underline
			| NodeKind::Strikethrough
			| NodeKind::Spoiler
			| NodeKind::Paragraph
			| NodeKind::Subtext
			| NodeKind::BlockQuote => {
				out.push_str(",\"value\":");
				self.json_nodes(out, Some(first), offsets);
			}
			NodeKind::Code => {
				out.push_str(",\"value\":");
				write_string(out, text(node.inner));
			}
			NodeKind::CodeBlock => {
				out.push_str(",\"value\":{\"lang\":");

				if node.flags & FLAG_HAS_LANG != 0 {
					write_string(out, text(node.a));
				} else {
					out.push_str("null");
				}

				out.push_str(",\"content\":");
				write_string(out, text(node.inner));
				out.push('}');
			}
			NodeKind::Link => {
				let kind = link_kind(node.aux);

				out.push_str(",\"value\":{\"type\":");
				write_string(out, kind.name());
				out.push_str(",\"value\":{\"url\":");
				write_string(out, text(node.a));

				if kind == LinkKind::Masked {
					out.push_str(",\"content\":");
					self.json_nodes(out, Some(first), offsets);
				}

				out.push_str("}}");
			}
			NodeKind::Mention => {
				let kind = mention_kind(node.aux);

				out.push_str(",\"value\":{\"type\":");
				write_string(out, kind.name());

				match kind {
					MentionKind::Everyone | MentionKind::Here => {}
					MentionKind::Command => {
						out.push_str(",\"value\":{\"name\":");
						write_string(out, text(node.inner));
						out.push_str(",\"id\":");
						write_string(out, text(node.a));
						out.push('}');
					}
					_ => {
						out.push_str(",\"value\":");
						write_string(out, text(node.a));
					}
				}

				out.push('}');
			}
			NodeKind::Emoji => {
				if node.aux == EMOJI_UNICODE {
					out.push_str(",\"value\":{\"type\":\"unicode\",\"value\":");
					write_string(out, text(node.inner));
					out.push('}');
				} else {
					out.push_str(",\"value\":{\"type\":\"custom\",\"value\":{\"id\":");
					write_string(out, text(node.a));
					out.push_str(",\"name\":");
					write_string(out, text(node.inner));
					out.push_str(if node.flags & FLAG_ANIMATED != 0 {
						",\"animated\":true}}"
					} else {
						",\"animated\":false}}"
					});
				}
			}
			NodeKind::Timestamp => {
				out.push_str(&format!(
					",\"value\":{{\"timestamp\":{},\"format\":\"{}\"}}",
					parse_integer(text(node.a)),
					node.aux as u8 as char
				));
			}
			NodeKind::Custom | NodeKind::CustomBlock => {
				out.push_str(",\"value\":{\"rule\":");
				write_string(out, &self.rule_names[node.aux as usize]);
				out.push_str(",\"captures\":[");

				for (index, capture) in self.captures[node.a.range()].iter().enumerate() {
					if index > 0 {
						out.push(',');
					}

					if capture.is_none() {
						out.push_str("null");
					} else {
						write_string(out, text(*capture));
					}
				}

				out.push(']');

				if node.flags & FLAG_HAS_CONTENT != 0 {
					out.push_str(",\"content\":");
					self.json_nodes(out, Some(first), offsets);
				}

				out.push('}');
			}
			NodeKind::Image => {
				out.push_str(",\"value\":{\"url\":");
				write_string(out, text(node.a));
				out.push_str(",\"alt\":");
				write_string(out, text(node.inner));
				out.push('}');
			}
			NodeKind::Alert => {
				out.push_str(",\"value\":{\"kind\":");
				write_string(out, alert_kind(node.aux).name());
				out.push_str(",\"content\":");
				self.json_nodes(out, Some(first), offsets);
				out.push('}');
			}
			NodeKind::Heading => {
				out.push_str(&format!(",\"value\":{{\"level\":{},\"content\":", node.aux));
				self.json_nodes(out, Some(first), offsets);
				out.push('}');
			}
			NodeKind::List => {
				out.push_str(",\"value\":{\"ordered\":");
				out.push_str(if node.flags & FLAG_ORDERED != 0 { "true" } else { "false" });
				out.push_str(",\"start\":");

				if node.flags & FLAG_ORDERED != 0 {
					out.push_str(&parse_integer(text(node.a)).to_string());
				} else {
					out.push_str("null");
				}

				out.push_str(",\"items\":[");

				for (index, item) in list_items(self, first).enumerate() {
					if index > 0 {
						out.push(',');
					}

					self.json_nodes(out, Some(item), offsets);
				}

				out.push_str("]}");
			}
			NodeKind::Table => {
				out.push_str(",\"value\":{\"align\":[");

				for (index, align) in text(node.a).bytes().enumerate() {
					if index > 0 {
						out.push(',');
					}

					out.push_str(match align {
						b'l' => "\"left\"",
						b'c' => "\"center\"",
						b'r' => "\"right\"",
						_ => "null",
					});
				}

				let mut rows = list_items(self, first);

				out.push_str("],\"header\":");

				if let Some(header) = rows.next() {
					self.json_cells(out, header, offsets);
				}

				out.push_str(",\"rows\":[");

				for (index, row) in rows.enumerate() {
					if index > 0 {
						out.push(',');
					}

					self.json_cells(out, row, offsets);
				}

				out.push_str("]}");
			}
			NodeKind::TableRow => self.json_cells(out, first, offsets),
			NodeKind::ListItem | NodeKind::TableCell => self.json_nodes(out, Some(first), offsets),
			NodeKind::Empty => {}
		}

		self.json_span(out, first, first, offsets);
		out.push('}');
	}
}

/// Reusable buffers for [`Document::encode_binary`].
#[derive(Default)]
pub struct BinaryOutput {
	pub words: Vec<u32>,
	pub strings: Vec<u8>,
	string_units: u32,
	block_starts: Vec<u32>,
	/// Lists whose child count is still being counted: (count word, end node, count).
	open_lists: Vec<(usize, usize, u32)>,
}

impl BinaryOutput {
	fn string(&mut self, text: &str, unit: OffsetUnit) {
		let length = string_units(text, unit);

		self.words.push(self.string_units);
		self.words.push(length);
		self.strings.extend_from_slice(text.as_bytes());
		self.string_units += length;
	}

	fn no_string(&mut self) {
		self.words.push(NO_STRING);
		self.words.push(0);
	}
}

impl Document {
	/// Encodes the tree for the JS decoder (see the module docs).
	pub fn encode_binary(&self, input: &str, unit: OffsetUnit, positions: bool, out: &mut BinaryOutput) {
		let offsets = Offsets::new(input, unit, positions);
		let offsets = positions.then_some(&offsets);
		let text = |span: Span| self.text(span);
		let mut block_starts = core::mem::take(&mut out.block_starts);
		let mut open_lists = core::mem::take(&mut out.open_lists);

		block_starts.clear();
		open_lists.clear();

		out.words.clear();
		out.strings.clear();
		out.string_units = 0;
		out.words.reserve(self.nodes.len() * 3 + 4);
		out.strings.reserve(input.len());
		out.words.extend([BINARY_MAGIC, positions as u32, 0]);
		open_lists.push((out.words.len(), self.nodes.len(), 0));
		out.words.push(0);

		// The arena is already in output order, so one pass writes every node;
		// a list's count is patched in once the pass leaves its subtree.
		let mut index = 0;

		while index < self.nodes.len() {
			while let Some(&(count_at, end, count)) = open_lists.last()
				&& end <= index
			{
				out.words[count_at] = count;
				open_lists.pop();
			}

			let node = &self.nodes[index];
			let open_children = |out: &mut BinaryOutput, lists: &mut Vec<(usize, usize, u32)>| {
				lists.push((out.words.len(), index + node.subtree as usize, 0));
				out.words.push(0);
			};
			let siblings_end = open_lists.last().map_or(self.nodes.len(), |&(_, end, _)| end);

			if let Some(list) = open_lists.last_mut() {
				list.2 += 1;
			}

			if matches!(node.kind, NodeKind::ListItem | NodeKind::TableRow | NodeKind::TableCell) {
				open_children(out, &mut open_lists);
				index += 1;
				continue;
			}

			if open_lists.len() == 1 {
				block_starts.push(out.words.len() as u32);
			}

			let mut group_end = index + 1;

			if node.kind == NodeKind::Text {
				while group_end < siblings_end && self.nodes[group_end].kind == NodeKind::Text {
					group_end += 1;
				}
			}

			out.words.push(node.kind as u32 | (node.aux as u32) << 8 | (node.flags as u32) << 24);

			if let Some(offsets) = offsets {
				let (span, inner) = self.node_ranges(index, group_end - 1);

				out.words.extend([
					offsets.convert(span.start, START),
					offsets.convert(span.end, END),
					offsets.convert(inner.start, START),
					offsets.convert(inner.end, END),
				]);
			}

			match node.kind {
				NodeKind::Text => {
					let start = out.string_units;
					let mut length = 0;

					for piece in &self.nodes[index..group_end] {
						let piece = text(piece.inner);

						length += string_units(piece, unit);
						out.strings.extend_from_slice(piece.as_bytes());
					}

					out.string_units += length;
					out.words.extend([start, length]);
				}
				NodeKind::Code => out.string(text(node.inner), unit),
				NodeKind::Timestamp => {
					let timestamp = parse_integer(text(node.a));
					let magnitude = timestamp.unsigned_abs();

					out.words.extend([(timestamp < 0) as u32, magnitude as u32, (magnitude >> 32) as u32]);
				}
				NodeKind::CodeBlock => {
					if node.flags & FLAG_HAS_LANG != 0 {
						out.string(text(node.a), unit);
					} else {
						out.no_string();
					}

					out.string(text(node.inner), unit);
				}
				NodeKind::Link => {
					out.string(text(node.a), unit);

					if link_kind(node.aux) == LinkKind::Masked {
						open_children(out, &mut open_lists);
					}
				}
				NodeKind::Mention => match mention_kind(node.aux) {
					MentionKind::Everyone | MentionKind::Here => {}
					MentionKind::Command => {
						out.string(text(node.inner), unit);
						out.string(text(node.a), unit);
					}
					_ => out.string(text(node.a), unit),
				},
				NodeKind::Emoji => {
					if node.aux == EMOJI_UNICODE {
						out.string(text(node.inner), unit);
					} else {
						out.string(text(node.a), unit);
						out.string(text(node.inner), unit);
					}
				}
				NodeKind::Custom | NodeKind::CustomBlock => {
					let captures = &self.captures[node.a.range()];

					out.words.push(captures.len() as u32);

					for &capture in captures {
						if capture.is_none() {
							out.no_string();
						} else {
							out.string(text(capture), unit);
						}
					}

					if node.flags & FLAG_HAS_CONTENT != 0 {
						open_children(out, &mut open_lists);
					}
				}
				NodeKind::List => {
					if node.flags & FLAG_ORDERED != 0 {
						out.words.push(parse_integer(text(node.a)) as u32);
					}

					open_children(out, &mut open_lists);
				}
				NodeKind::Table => {
					out.string(text(node.a), unit);
					open_children(out, &mut open_lists);
				}
				NodeKind::Image => {
					out.string(text(node.a), unit);
					out.string(text(node.inner), unit);
				}
				NodeKind::Empty | NodeKind::ListItem | NodeKind::TableRow | NodeKind::TableCell => {}
				NodeKind::Bold
				| NodeKind::Italic
				| NodeKind::Underline
				| NodeKind::Strikethrough
				| NodeKind::Spoiler
				| NodeKind::Paragraph
				| NodeKind::Heading
				| NodeKind::Subtext
				| NodeKind::BlockQuote
				| NodeKind::Alert => open_children(out, &mut open_lists),
			}

			index = group_end;
		}

		for &(count_at, _, count) in open_lists.iter().rev() {
			out.words[count_at] = count;
		}

		out.words[2] = out.words.len() as u32;
		out.words.extend_from_slice(&block_starts);
		out.block_starts = block_starts;
		out.open_lists = open_lists;
	}
}
