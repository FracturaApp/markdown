//! Block structure.
//!
//! Lines are classified in order: custom block rules, blank lines, quotes
//! (`> ` lines, or `>>> ` for the rest of the message; with alerts on, a `> `
//! quote opening with `[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`,
//! `[!CAUTION]` or `[!DANGER]` is an alert), headings (`#`–`###`),
//! subtext (`-# `), list items (`-`, `*`, `1.`), tables, and paragraphs.
//! Headings, subtext and table cells hold inline content only, so block
//! syntax inside them stays text. Quote and list item bodies are parsed
//! again as blocks, without quotes.
//!
//! A table is a row of pipe-separated header cells, then a delimiter row of
//! `---` cells with the same count (a `:` on the left, right or both sides
//! aligns the column), then body rows until a line without a pipe or one
//! that starts other block syntax. `\|` is a literal pipe anywhere in a
//! cell, code included. Body rows keep at most one cell per column; missing
//! cells are left out rather than padded, so output stays proportional to
//! input.
//!
//! Paragraphs run until a blank line or a line that starts other block
//! syntax, except inside a code block: a ```` ``` ```` that opens on a line
//! keeps every following line in the paragraph until it closes.

use crate::ast::{AlertKind, FLAG_HAS_CONTENT, FLAG_ORDERED, NodeKind, RawNode, Span};
use crate::chars::{find_short, is_blank, skip_blanks, skip_byte, skip_digits};
use crate::inline::RegionFences;
use crate::options::Features;
use crate::session::Session;

#[derive(Clone, Copy)]
struct Context {
	quotes: bool,
	rest_quote: bool,
	list_depth: u8,
}

#[derive(Clone, Copy)]
struct Marker {
	indent: usize,
	ordered: bool,
	number: (usize, usize),
	content: usize,
}

/// Longest ordered list number; longer digit runs are text.
const MAX_LIST_NUMBER_DIGITS: usize = 9;

impl Session<'_> {
	pub(crate) fn parse_document(&mut self) {
		let end = self.store.len();

		if self.options.inline_only {
			if end > 0 {
				let paragraph = self.open_block(NodeKind::Paragraph, 0, Span::new(0, end));

				self.parse_inline(0, end, true, 0);
				self.close_block(paragraph, end);
			}

			return;
		}

		self.parse_blocks(0, end, Context { quotes: true, rest_quote: true, list_depth: 0 });
	}

	#[inline]
	fn find_line_end(&self, from: usize, end: usize) -> usize {
		memchr::memchr(b'\n', &self.store.bytes()[from..end]).map_or(end, |offset| from + offset)
	}

	fn open_block(&mut self, kind: NodeKind, start: usize, inner: Span) -> usize {
		self.push_node(RawNode::new(kind, inner), Span::new(start, start))
	}

	fn close_block(&mut self, index: usize, end: usize) {
		self.nodes[index].subtree = (self.nodes.len() - index) as u32;
		self.set_span_end(index, end);
	}

	fn parse_blocks(&mut self, start: usize, end: usize, context: Context) {
		let features = self.options.features;
		let mut fences = RegionFences::default();
		let mut line_start = start;
		// Set when the paragraph before this line already found where it ends.
		let mut known_line_end = None;

		while line_start < end {
			let line_end = known_line_end.take().unwrap_or_else(|| self.find_line_end(line_start, end));
			let next = if line_end < end { line_end + 1 } else { end };

			if self.custom_block(line_start, line_end) {
				line_start = next;
				continue;
			}

			if self.is_blank_line(line_start, line_end) {
				let empty = self.open_block(NodeKind::Empty, line_start, Span::new(line_start, line_end));

				self.close_block(empty, line_end);
				line_start = next;
				continue;
			}

			if !may_start_block(self.store.bytes()[line_start]) {
				(line_start, known_line_end) = self.table_or_paragraph(line_start, line_end, end, context, &mut fences);
				continue;
			}

			if context.quotes && features.contains(Features::BLOCK_QUOTES) {
				if context.rest_quote
					&& let Some(content_start) = self.rest_quote_start(line_start, line_end, end)
				{
					let quote = self.open_block(NodeKind::BlockQuote, line_start, Span::new(content_start, end));

					self.parse_blocks(content_start, end, Context { quotes: false, rest_quote: false, ..context });
					self.close_block(quote, end);
					break;
				}

				if self.quote_content(line_start, line_end, false).is_some() {
					line_start = self.parse_quote(line_start, end, context);
					continue;
				}
			}

			if let Some((level, content_start, content_end)) = self.heading(line_start, line_end) {
				let heading = self.open_block(NodeKind::Heading, line_start, Span::new(content_start, content_end));

				self.nodes[heading].aux = level as u16;
				self.parse_inline(content_start, content_end, false, 0);
				self.close_block(heading, line_end);
				line_start = next;
				continue;
			}

			if let Some((content_start, content_end)) = self.subtext(line_start, line_end) {
				let subtext = self.open_block(NodeKind::Subtext, line_start, Span::new(content_start, content_end));

				self.parse_inline(content_start, content_end, false, 0);
				self.close_block(subtext, line_end);
				line_start = next;
				continue;
			}

			if let Some(marker) = self.list_marker(line_start, line_end, context) {
				line_start = self.parse_list(line_start, end, marker, context, &mut fences);
				continue;
			}

			(line_start, known_line_end) = self.table_or_paragraph(line_start, line_end, end, context, &mut fences);
		}
	}

	/// Returns the next line's start, and its end when already known.
	fn table_or_paragraph(
		&mut self,
		line_start: usize,
		line_end: usize,
		end: usize,
		context: Context,
		fences: &mut RegionFences,
	) -> (usize, Option<usize>) {
		match self.table_start(line_start, line_end, end) {
			Some(delimiter_end) => (self.parse_table(line_start, line_end, delimiter_end, end, context), None),
			None => self.parse_paragraph(line_start, line_end, end, context, fences),
		}
	}

	fn is_blank_line(&self, start: usize, end: usize) -> bool {
		self.store.bytes()[start..end].iter().all(|&byte| is_blank(byte))
	}

	/// `>>> ` quotes the rest of the message. Returns where the quote's content starts.
	fn rest_quote_start(&self, line_start: usize, line_end: usize, end: usize) -> Option<usize> {
		let src = self.store.bytes();

		if !src[line_start..line_end].starts_with(b">>>") {
			return None;
		}

		let after = line_start + 3;

		if after == line_end {
			Some(if line_end < end { line_end + 1 } else { end })
		} else if is_blank(src[after]) {
			Some(after + 1)
		} else {
			None
		}
	}

	/// Content start of a `> ` quote line. Continuation lines may be a bare `>`.
	fn quote_content(&self, line_start: usize, line_end: usize, continuation: bool) -> Option<usize> {
		let src = self.store.bytes();

		if line_start >= line_end || src[line_start] != b'>' {
			return None;
		}

		let after = line_start + 1;

		if after < line_end && is_blank(src[after]) {
			Some(after + 1)
		} else if after == line_end && continuation {
			Some(after)
		} else {
			None
		}
	}

	fn parse_quote(&mut self, first_line: usize, end: usize, context: Context) -> usize {
		let mut segments: Vec<(usize, usize)> = Vec::new();
		let mut line_start = first_line;
		let mut last_end = first_line;

		while line_start < end {
			let line_end = self.find_line_end(line_start, end);
			let Some(content_start) = self.quote_content(line_start, line_end, !segments.is_empty()) else {
				break;
			};

			segments.push((content_start, line_end));
			last_end = line_end;
			line_start = if line_end < end { line_end + 1 } else { end };
		}

		let content = self.join_segments(&segments);
		let (kind, aux, body_start) = match self.alert_marker(content.start as usize, content.end as usize) {
			Some((alert, body_start)) => (NodeKind::Alert, alert as u16, body_start),
			None => (NodeKind::BlockQuote, 0, content.start as usize),
		};
		let quote = self.open_block(kind, first_line, Span::new(body_start, content.end as usize));

		self.nodes[quote].aux = aux;
		self.parse_blocks(body_start, content.end as usize, Context { quotes: false, rest_quote: false, ..context });
		self.close_block(quote, last_end);
		line_start
	}

	/// `[!NOTE]` (any case) opening a quote, then the end of the line or a blank and the first line's text. Returns
	/// the kind and where the alert's body starts.
	fn alert_marker(&self, start: usize, end: usize) -> Option<(AlertKind, usize)> {
		if !self.options.features.contains(Features::ALERTS) {
			return None;
		}

		let src = self.store.bytes();

		if !src[start..end].starts_with(b"[!") {
			return None;
		}

		let name_start = start + 2;
		let name_end = name_start + src[name_start..end].iter().take_while(|byte| byte.is_ascii_alphabetic()).count();

		if name_end >= end || src[name_end] != b']' {
			return None;
		}

		let alert = AlertKind::ALL
			.into_iter()
			.find(|alert| alert.name().as_bytes().eq_ignore_ascii_case(&src[name_start..name_end]))?;
		let after = name_end + 1;

		if after == end {
			return Some((alert, end));
		}

		if src[after] == b'\n' {
			return Some((alert, after + 1));
		}

		if !is_blank(src[after]) {
			return None;
		}

		let text_start = skip_blanks(src, after, end);

		Some((alert, if text_start < end && src[text_start] == b'\n' { text_start + 1 } else { text_start }))
	}

	/// Lines as one contiguous range, copying them into a derived buffer
	/// when they are not already adjacent.
	fn join_segments(&mut self, segments: &[(usize, usize)]) -> Span {
		if let [(start, end)] = segments {
			return Span::new(*start, *end);
		}

		self.store.begin();

		for (index, &(start, end)) in segments.iter().enumerate() {
			if index > 0 {
				self.store.synthesize(b"\n", start);
			}

			self.store.copy(start, end);
		}

		self.store.finish()
	}

	/// `#`, `##` or `###`, whitespace, then content.
	fn heading(&self, line_start: usize, line_end: usize) -> Option<(usize, usize, usize)> {
		if !self.options.features.contains(Features::HEADINGS) {
			return None;
		}

		let src = self.store.bytes();
		let hashes_end = skip_byte(src, line_start, line_end, b'#');
		let level = hashes_end - line_start;

		if level == 0 || level > 3 || hashes_end >= line_end || !is_blank(src[hashes_end]) {
			return None;
		}

		let (content_start, content_end) = self.trim(hashes_end, line_end)?;

		Some((level, content_start, content_end))
	}

	/// `-#`, whitespace, then content.
	fn subtext(&self, line_start: usize, line_end: usize) -> Option<(usize, usize)> {
		if !self.options.features.contains(Features::SUBTEXT) {
			return None;
		}

		let src = self.store.bytes();

		if !src[line_start..line_end].starts_with(b"-#") || line_start + 2 >= line_end || !is_blank(src[line_start + 2])
		{
			return None;
		}

		self.trim(line_start + 2, line_end)
	}

	/// Content between the surrounding spaces and tabs, if any is left.
	fn trim(&self, start: usize, end: usize) -> Option<(usize, usize)> {
		let src = self.store.bytes();
		let content_start = skip_blanks(src, start, end);
		let mut content_end = end;

		while content_end > content_start && is_blank(src[content_end - 1]) {
			content_end -= 1;
		}

		(content_start < content_end).then_some((content_start, content_end))
	}

	fn list_marker(&self, line_start: usize, line_end: usize, context: Context) -> Option<Marker> {
		if !self.options.features.contains(Features::LISTS) || context.list_depth >= self.options.max_list_depth {
			return None;
		}

		let src = self.store.bytes();
		let marker_start = skip_byte(src, line_start, line_end, b' ');

		if marker_start >= line_end {
			return None;
		}

		let (marker_end, ordered, number) = match src[marker_start] {
			b'-' | b'*' => (marker_start + 1, false, (marker_start, marker_start)),
			b'0'..=b'9' => {
				let digits_end = skip_digits(src, marker_start, line_end);

				if digits_end - marker_start > MAX_LIST_NUMBER_DIGITS
					|| digits_end >= line_end
					|| src[digits_end] != b'.'
				{
					return None;
				}

				(digits_end + 1, true, (marker_start, digits_end))
			}
			_ => return None,
		};

		if marker_end >= line_end || !is_blank(src[marker_end]) {
			return None;
		}

		let content = skip_blanks(src, marker_end, line_end);

		(content < line_end).then_some(Marker { indent: marker_start - line_start, ordered, number, content })
	}

	fn parse_list(
		&mut self,
		first_line: usize,
		end: usize,
		first: Marker,
		context: Context,
		fences: &mut RegionFences,
	) -> usize {
		let code_blocks = self.options.features.contains(Features::CODE_BLOCKS);
		let list = self.open_block(NodeKind::List, first_line, Span::new(first_line, first_line));

		if first.ordered {
			self.nodes[list].flags |= FLAG_ORDERED;
			self.nodes[list].a = Span::new(first.number.0, first.number.1);
		}

		let mut segments: Vec<(usize, usize)> = Vec::new();
		let mut line_start = first_line;
		let mut marker = first;

		loop {
			let line_end = self.find_line_end(line_start, end);
			let column = marker.content - line_start;
			let mut fence_end = if code_blocks {
				self.fence_scan(marker.content, line_end, (marker.content, end), fences)
			} else {
				None
			};
			let mut item_end = line_end;
			let mut next_line = if line_end < end { line_end + 1 } else { end };
			let mut next_marker = None;

			segments.clear();
			segments.push((marker.content, line_end));

			while next_line < end {
				let next_end = self.find_line_end(next_line, end);
				let inside_fence = fence_end.is_some_and(|fence| fence > next_line);
				let leading = skip_byte(self.store.bytes(), next_line, next_end, b' ') - next_line;

				if !inside_fence {
					if self.is_blank_line(next_line, next_end) {
						break;
					}

					if leading <= marker.indent {
						if leading == marker.indent {
							next_marker = self
								.list_marker(next_line, next_end, context)
								.filter(|candidate| candidate.ordered == marker.ordered);
						}

						break;
					}
				}

				let content_start = next_line + leading.min(column);

				segments.push((content_start, next_end));

				if code_blocks {
					let scan_from = fence_end.filter(|&fence| fence > content_start).unwrap_or(content_start);

					fence_end = if scan_from > next_end {
						fence_end
					} else {
						self.fence_scan(scan_from, next_end, (scan_from, end), fences)
					};
				}

				item_end = next_end;
				next_line = if next_end < end { next_end + 1 } else { end };
			}

			let content = self.join_segments(&segments);
			let item = self.open_block(NodeKind::ListItem, line_start, content);

			self.parse_blocks(
				content.start as usize,
				content.end as usize,
				Context { quotes: false, rest_quote: false, list_depth: context.list_depth + 1 },
			);
			self.close_block(item, item_end);

			match next_marker {
				Some(found) => {
					line_start = next_line;
					marker = found;
				}
				None => {
					self.nodes[list].inner = Span::new(first_line, item_end);
					self.close_block(list, item_end);
					return next_line;
				}
			}
		}
	}

	fn parse_paragraph(
		&mut self,
		first_line: usize,
		first_line_end: usize,
		end: usize,
		context: Context,
		fences: &mut RegionFences,
	) -> (usize, Option<usize>) {
		let code_blocks = self.options.features.contains(Features::CODE_BLOCKS);
		let mut line_end = first_line_end;
		let mut scan_from = first_line;
		let next = loop {
			if code_blocks {
				while let Some(fence_end) = self.fence_scan(scan_from, line_end, (scan_from, end), fences) {
					scan_from = fence_end;
					line_end = self.find_line_end(fence_end, end);
				}
			}

			if line_end >= end {
				break (end, None);
			}

			let next = line_end + 1;
			let next_end = self.find_line_end(next, end);

			if self.interrupts(next, next_end, end, context) {
				break (next, Some(next_end));
			}

			scan_from = next;
			line_end = next_end;
		};
		let paragraph = self.open_block(NodeKind::Paragraph, first_line, Span::new(first_line, line_end));

		self.parse_inline(first_line, line_end, true, 0);
		self.close_block(paragraph, line_end);
		next
	}

	/// Whether a line ends the paragraph above it.
	fn interrupts(&mut self, line_start: usize, line_end: usize, end: usize, context: Context) -> bool {
		self.is_blank_line(line_start, line_end)
			|| self.starts_block(line_start, line_end, context)
			|| self.table_start(line_start, line_end, end).is_some()
	}

	/// Whether a non-blank line starts a single-line-detectable block. Ordered
	/// lists only count when they start at 1, so a sentence can wrap onto a
	/// line that begins with a number.
	fn starts_block(&mut self, line_start: usize, line_end: usize, context: Context) -> bool {
		if !may_start_block(self.store.bytes()[line_start]) && self.rules.block.is_empty() {
			return false;
		}

		if context.quotes
			&& self.options.features.contains(Features::BLOCK_QUOTES)
			&& ((context.rest_quote && self.rest_quote_start(line_start, line_end, line_end).is_some())
				|| self.quote_content(line_start, line_end, false).is_some())
		{
			return true;
		}

		if self.heading(line_start, line_end).is_some() || self.subtext(line_start, line_end).is_some() {
			return true;
		}

		if let Some(marker) = self.list_marker(line_start, line_end, context) {
			let src = self.store.bytes();

			if !marker.ordered || &src[marker.number.0..marker.number.1] == b"1" {
				return true;
			}
		}

		self.matches_custom_block(line_start, line_end)
	}

	/// End of the delimiter row when a table header starts at this line.
	fn table_start(&self, line_start: usize, line_end: usize, end: usize) -> Option<usize> {
		let delimiter_start = line_end + 1;

		if !self.options.features.contains(Features::TABLES)
			|| delimiter_start >= end
			|| !matches!(self.store.bytes()[delimiter_start], b'|' | b':' | b'-' | b' ' | b'\t')
		{
			return None;
		}

		let src = self.store.bytes();

		memchr::memchr(b'|', &src[line_start..line_end])?;

		let delimiter_end = self.find_line_end(delimiter_start, end);
		let columns = delimiter_columns(src, delimiter_start, delimiter_end)?;
		let mut header = RowCells::new(src, line_start, line_end);
		let mut header_columns = 0;

		while header.next(src).is_some() {
			header_columns += 1;
		}

		(header_columns == columns).then_some(delimiter_end)
	}

	fn parse_table(
		&mut self,
		header_start: usize,
		header_end: usize,
		delimiter_end: usize,
		end: usize,
		context: Context,
	) -> usize {
		let delimiter_start = header_end + 1;
		let mut align = Vec::new();
		let mut delimiter = RowCells::new(self.store.bytes(), delimiter_start, delimiter_end);

		while let Some((cell_start, cell_end)) = delimiter.next(self.store.bytes()) {
			let cell = &self.store.bytes()[cell_start..cell_end];

			align.push(match (cell[0] == b':', cell[cell.len() - 1] == b':') {
				(true, true) => b'c',
				(true, false) => b'l',
				(false, true) => b'r',
				(false, false) => b'-',
			});
		}

		self.store.begin();
		self.store.synthesize(&align, delimiter_start);

		let align_span = self.store.finish();
		let table = self.open_block(NodeKind::Table, header_start, Span::new(header_start, header_start));
		let mut last_end = delimiter_end;
		let mut line_start = if delimiter_end < end { delimiter_end + 1 } else { end };

		self.nodes[table].a = align_span;
		self.table_row(header_start, header_end, align.len());

		while line_start < end {
			let line_end = self.find_line_end(line_start, end);

			if memchr::memchr(b'|', &self.store.bytes()[line_start..line_end]).is_none()
				|| self.starts_block(line_start, line_end, context)
			{
				break;
			}

			self.table_row(line_start, line_end, align.len());
			last_end = line_end;
			line_start = if line_end < end { line_end + 1 } else { end };
		}

		self.nodes[table].inner = Span::new(header_start, last_end);
		self.close_block(table, last_end);
		line_start
	}

	fn table_row(&mut self, line_start: usize, line_end: usize, columns: usize) {
		let row = self.open_block(NodeKind::TableRow, line_start, Span::new(line_start, line_end));
		let mut cells = RowCells::new(self.store.bytes(), line_start, line_end);

		for _ in 0..columns {
			let Some((cell_start, cell_end)) = cells.next(self.store.bytes()) else {
				break;
			};
			let content = self.cell_content(cell_start, cell_end);
			let cell = self.open_block(NodeKind::TableCell, cell_start, content);

			self.parse_inline(content.start as usize, content.end as usize, false, 0);
			self.close_block(cell, cell_end);
		}

		self.close_block(row, line_end);
	}

	/// Cell text with the backslash of every escaped pipe removed.
	fn cell_content(&mut self, start: usize, end: usize) -> Span {
		if find_short(&self.store.bytes()[start..end], b"\\|").is_none() {
			return Span::new(start, end);
		}

		let mut copied = start;
		let mut index = start;

		self.store.begin();

		while index < end {
			if self.store.bytes()[index] != b'\\' {
				index += 1;
				continue;
			}

			if index + 1 < end && self.store.bytes()[index + 1] == b'|' {
				self.store.copy(copied, index);
				copied = index + 1;
			}

			index += 2;
		}

		self.store.copy(copied, end);
		self.store.finish()
	}

	fn matches_custom_block(&mut self, line_start: usize, line_end: usize) -> bool {
		if self.rules.block.is_empty() || !self.options.features.contains(Features::CUSTOM_RULES) {
			return false;
		}

		let line = self.store.text(Span::new(line_start, line_end));

		self.rules.block.iter().any(|entry| {
			self.line_captures.clear();
			entry.rule.scan(line, &mut self.line_captures).is_some()
		})
	}

	/// Emits a custom block node when a block rule matches the line.
	fn custom_block(&mut self, line_start: usize, line_end: usize) -> bool {
		if self.rules.block.is_empty() || !self.options.features.contains(Features::CUSTOM_RULES) {
			return false;
		}

		let rules = self.rules;
		let line = self.store.text(Span::new(line_start, line_end));

		for entry in &rules.block {
			self.line_captures.clear();

			let Some(found) = entry.rule.scan(line, &mut self.line_captures) else {
				continue;
			};
			let first_capture = self.captures.len();

			self.captures.extend(self.line_captures.iter().map(|capture| {
				capture
					.as_ref()
					.map_or(Span::NONE, |capture| Span::new(line_start + capture.start, line_start + capture.end))
			}));

			let content = found.content.map(|content| (line_start + content.start, line_start + content.end));
			let inner = content.map_or(Span::new(line_start, line_end), |(start, end)| Span::new(start, end));
			let block = self.open_block(NodeKind::CustomBlock, line_start, inner);

			self.nodes[block].aux = entry.name as u16;
			self.nodes[block].a = Span::new(first_capture, self.captures.len());

			if let Some((content_start, content_end)) = content {
				self.nodes[block].flags |= FLAG_HAS_CONTENT;
				self.parse_inline(content_start, content_end, false, 0);
			}

			self.close_block(block, line_end);
			return true;
		}

		false
	}
}

/// Quotes, headings, subtext and list items start with one of these bytes
/// (list items may be indented), so most prose lines are ruled out by their
/// first byte.
#[inline]
fn may_start_block(first: u8) -> bool {
	matches!(first, b'>' | b'#' | b'-' | b'*' | b' ' | b'0'..=b'9')
}

/// Trimmed cell ranges of a table row, split on pipes that aren't escaped
/// with a backslash. A leading and a trailing pipe are optional.
struct RowCells {
	position: usize,
	end: usize,
	done: bool,
}

impl RowCells {
	fn new(src: &[u8], start: usize, end: usize) -> RowCells {
		let mut position = skip_blanks(src, start, end);
		let mut end = end;

		while end > position && is_blank(src[end - 1]) {
			end -= 1;
		}

		if position < end && src[position] == b'|' {
			position += 1;
		}

		RowCells { position, end, done: false }
	}

	fn next(&mut self, src: &[u8]) -> Option<(usize, usize)> {
		if self.done {
			return None;
		}

		let start = self.position;
		let mut index = start;

		while index < self.end && src[index] != b'|' {
			index += if src[index] == b'\\' { 2 } else { 1 };
		}

		let cell_end = index.min(self.end);

		// A pipe that ends the row closes the last cell instead of opening another.
		self.position = cell_end + 1;
		self.done = self.position >= self.end;

		let cell_start = skip_blanks(src, start, cell_end);
		let mut trimmed_end = cell_end;

		while trimmed_end > cell_start && is_blank(src[trimmed_end - 1]) {
			trimmed_end -= 1;
		}

		Some((cell_start, trimmed_end))
	}
}

/// Column count of a delimiter row: pipe-separated cells of `-` with an
/// optional `:` on either side. The row needs at least one pipe.
fn delimiter_columns(src: &[u8], start: usize, end: usize) -> Option<usize> {
	let line = &src[start..end];

	if !line.iter().all(|&byte| matches!(byte, b'|' | b':' | b'-' | b' ' | b'\t')) || !line.contains(&b'|') {
		return None;
	}

	let mut cells = RowCells::new(src, start, end);
	let mut columns = 0;

	while let Some((cell_start, cell_end)) = cells.next(src) {
		let cell = &src[cell_start..cell_end];
		let cell = cell.strip_prefix(b":").unwrap_or(cell);
		let dashes = cell.strip_suffix(b":").unwrap_or(cell);

		if dashes.is_empty() || dashes.iter().any(|&byte| byte != b'-') {
			return None;
		}

		columns += 1;
	}

	Some(columns)
}
