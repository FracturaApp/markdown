//! Inline parsing.
//!
//! 1. One left-to-right pass tokenizes the range: atomic tokens (escapes,
//!    code, mentions, emoji, timestamps, URLs, custom rules) are resolved on
//!    the spot; delimiter runs (`*`, `_`, `~`, `|`, custom) and `[` `]` are
//!    recorded.
//! 2. Delimiter runs are paired with CommonMark's emphasis algorithm: a closer
//!    matches the nearest compatible opener, everything between them that is
//!    still unmatched turns literal, and a per-kind floor keeps it linear.
//! 3. Items are emitted into the node arena.

pub(crate) mod atoms;

use crate::ast::{
	EMOJI_CUSTOM, EMOJI_UNICODE, FLAG_ANIMATED, FLAG_HAS_CONTENT, FLAG_HAS_LANG, LinkKind, MentionKind, NodeKind,
	RawNode, Span,
};
use crate::chars::{
	char_floor, char_len_at, decode_at, find_short, is_emoji_base, is_emoji_modifier, is_punctuation, is_whitespace,
	prev_char_start,
};
use crate::memo::Forward;
use crate::options::Features;
use crate::session::Session;
use atoms::{AngleToken, BacktickRuns, at_mention, bare_url, code_block, code_span, escape, image, link_destination};

const NONE: u32 = u32::MAX;

/// Delimiter kinds with a fixed slot; custom delimiter rules follow.
const SLOT_STAR: u8 = 0;
const SLOT_UNDERSCORE: u8 = 1;
const SLOT_TILDE: u8 = 2;
const SLOT_PIPE: u8 = 3;
pub(crate) const FIRST_CUSTOM_SLOT: u8 = 4;

#[derive(Clone, Copy)]
enum Item {
	Text { start: u32, end: u32 },
	Atom(u32),
	Run(u32),
	Open(u32),
	Close(u32),
}

struct Atom {
	node: RawNode,
	span: Span,
	/// Parsed as the node's inline children when emitted.
	content: Option<(u32, u32)>,
}

#[derive(Clone, Copy)]
struct Run {
	start: u32,
	len: u32,
	slot: u8,
	can_open: bool,
	can_close: bool,
	remaining: u32,
	prev: u32,
	next: u32,
	/// Matches this run closed, contiguous in creation order.
	close_first: u32,
	close_count: u32,
	/// Newest match this run opened; older ones chain through `Match::older_open`.
	open_head: u32,
	opened: u32,
}

#[derive(Clone, Copy)]
struct Match {
	used: u32,
	kind: NodeKind,
	rule: u16,
	older_open: u32,
}

#[derive(Clone, Copy)]
struct Bracket {
	position: u32,
	/// Last delimiter run before the bracket: the floor for emphasis inside the link text.
	run_floor: u32,
	forbidden_before: u32,
	active: bool,
	link: u32,
}

#[derive(Clone, Copy)]
struct Link {
	close_start: u32,
	end: u32,
	url: Span,
}

/// Reusable per-range state. Nested parses (custom rule content) take
/// another instance from the pool.
#[derive(Default)]
pub(crate) struct Scratch {
	items: Vec<Item>,
	atoms: Vec<Atom>,
	runs: Vec<Run>,
	matches: Vec<Match>,
	brackets: Vec<Bracket>,
	bracket_stack: Vec<u32>,
	links: Vec<Link>,
	first_run: u32,
	last_run: u32,
	forbidden: u32,
	fences: Forward,
	backticks: BacktickRuns,
	line_end: usize,
	line_valid: bool,
	emit_stack: Vec<u32>,
	openers_floor: Vec<u32>,
	/// Positions where a URL scheme (`http://`, `https://`, `steam://`) starts.
	url_starts: Vec<u32>,
	captures: Vec<Option<core::ops::Range<usize>>>,
}

impl Scratch {
	fn reset(&mut self) {
		self.items.clear();
		self.atoms.clear();
		self.runs.clear();
		self.matches.clear();
		self.brackets.clear();
		self.bracket_stack.clear();
		self.links.clear();
		self.first_run = NONE;
		self.last_run = NONE;
		self.forbidden = 0;
		self.fences = Forward::default();
		self.backticks.reset();
		self.line_valid = false;
		self.emit_stack.clear();
		self.url_starts.clear();
	}
}

/// Scan caches the block phase keeps per region for [`Session::fence_scan`].
#[derive(Clone, Copy, Default)]
pub(crate) struct RegionFences {
	backtick: Forward,
	fence: Forward,
}

#[derive(Clone, Copy)]
struct AtomMode {
	/// Code blocks are allowed in this content.
	code_blocks: bool,
	/// Scanning ahead for the block phase: the scratch is per line.
	dry_run: bool,
	/// A URL scheme starts here.
	url_candidate: bool,
}

/// What sits at a position that may start an atomic token.
enum Hit {
	Escape(usize),
	/// Plain text up to here (an unmatched backtick run).
	Skip(usize),
	Atom {
		end: usize,
		node: RawNode,
		content: Option<(u32, u32)>,
		forbidden_in_links: bool,
	},
}

impl Session<'_> {
	/// Parses `start..end` as inline content, appending nodes to the arena.
	pub(crate) fn parse_inline(&mut self, start: usize, end: usize, code_blocks: bool, depth: u16) {
		let special = &self.rules.special;
		let content = &self.src()[start..end];

		// Newlines only matter to open link brackets, so they don't count here.
		// Bare URLs need a `://`, so ranges without a colon skip that search.
		let mut colon = false;

		if content.iter().all(|&byte| {
			colon |= byte == b':';
			!special[byte as usize] || byte == b'\n'
		}) && !(colon && self.options.features.contains(Features::URLS) && find_short(content, b"://").is_some())
		{
			let mut mergeable = NONE;

			self.emit_text(start, end, &mut mergeable);
			return;
		}

		let mut scratch = self.scratch_pool.pop().unwrap_or_default();

		scratch.reset();
		self.tokenize(&mut scratch, start, end, code_blocks);
		self.process_emphasis(&mut scratch, NONE);
		self.emit(&mut scratch, code_blocks, depth);
		self.scratch_pool.push(scratch);
	}

	/// Runs the tokenizer's atom recognition over one line to find a code
	/// block that opens on it and closes on a later line. Returns the code
	/// block's end, so the block phase never splits a code block apart.
	pub(crate) fn fence_scan(
		&mut self,
		from: usize,
		line_end: usize,
		region: (usize, usize),
		fences: &mut RegionFences,
	) -> Option<usize> {
		// Only a line containing ``` can open a code block.
		let src = self.store.bytes();
		let next_backtick = fences.backtick.get(from, |cursor| {
			memchr::memchr(b'`', &src[cursor..region.1]).map_or(crate::memo::NOT_FOUND, |offset| cursor + offset)
		});

		if next_backtick >= line_end || find_short(&src[next_backtick..line_end], b"```").is_none() {
			return None;
		}

		let mut scratch = self.scratch_pool.pop().unwrap_or_default();

		scratch.reset();
		scratch.fences = fences.fence;

		let mut position = from;
		let mut crossing = None;

		while position < line_end {
			let byte = self.src()[position];
			let url_candidate =
				matches!(byte, b'h' | b'H' | b's' | b'S') && could_start_url(self.src(), position, region.0);

			if !self.rules.atom_start[byte as usize] && !url_candidate {
				position += 1;
				continue;
			}

			let mode = AtomMode { code_blocks: true, dry_run: true, url_candidate };

			match self.atom_at(&mut scratch, position, region, line_end, mode) {
				Some(Hit::Escape(end) | Hit::Skip(end)) => position = end,
				Some(Hit::Atom { end, .. }) => {
					if end > line_end {
						crossing = Some(end);
						break;
					}

					position = end;
				}
				None => position += 1,
			}
		}

		fences.fence = scratch.fences;
		self.scratch_pool.push(scratch);
		crossing
	}

	#[inline(always)]
	fn src(&self) -> &[u8] {
		self.store.bytes()
	}

	fn line_end(&self, scratch: &mut Scratch, position: usize, end: usize) -> usize {
		if !scratch.line_valid || position > scratch.line_end {
			scratch.line_end =
				memchr::memchr(b'\n', &self.src()[position..end]).map_or(end, |offset| position + offset);
			scratch.line_valid = true;
		}

		scratch.line_end
	}

	fn atom_at(
		&mut self,
		scratch: &mut Scratch,
		position: usize,
		range: (usize, usize),
		line_end: usize,
		mode: AtomMode,
	) -> Option<Hit> {
		let AtomMode { code_blocks, dry_run, url_candidate } = mode;
		let features = self.options.features;
		let byte = self.src()[position];

		if features.contains(Features::CUSTOM_RULES)
			&& self.rules.inline_trigger[byte as usize]
			&& let Some(hit) = self.custom_atom(scratch, position, line_end)
		{
			return Some(hit);
		}

		match byte {
			b'\\' => escape(self.src(), position, range.1).map(Hit::Escape),
			b'`' => self.backtick_atom(scratch, position, range, line_end, code_blocks, dry_run),
			b'<' => self.angle_atom(position, line_end),
			b'@' if features.contains(Features::MENTIONS) => {
				let (end, everyone) = at_mention(self.src(), position, range.0, line_end)?;
				let mut node = RawNode::new(NodeKind::Mention, Span::new(position, end));

				node.aux = if everyone { MentionKind::Everyone } else { MentionKind::Here } as u16;
				Some(Hit::Atom { end, node, content: None, forbidden_in_links: true })
			}
			b'h' | b'H' | b's' | b'S' if url_candidate && features.contains(Features::URLS) => {
				let end = bare_url(self.src(), position, range.0, line_end)?;

				Some(Hit::Atom {
					end,
					node: link_node(LinkKind::Url, (position, end)),
					content: None,
					forbidden_in_links: true,
				})
			}
			_ => None,
		}
	}

	fn backtick_atom(
		&mut self,
		scratch: &mut Scratch,
		position: usize,
		range: (usize, usize),
		line_end: usize,
		code_blocks: bool,
		dry_run: bool,
	) -> Option<Hit> {
		let features = self.options.features;
		let run_end = crate::chars::skip_byte(self.src(), position, range.1, b'`');

		if code_blocks
			&& run_end - position >= 3
			&& features.contains(Features::CODE_BLOCKS)
			&& let Some(block) = code_block(self.src(), position, range.1, &mut scratch.fences)
		{
			let mut node = RawNode::new(NodeKind::CodeBlock, Span::new(block.content.0, block.content.1));

			if let Some((lang_start, lang_end)) = block.lang {
				node.flags |= FLAG_HAS_LANG;
				node.a = Span::new(lang_start, lang_end);
			}

			return Some(Hit::Atom { end: block.end, node, content: None, forbidden_in_links: true });
		}

		if features.contains(Features::INLINE_CODE) {
			// The fence scan resets its scratch per line, so it indexes only
			// the line; the tokenizer indexes its whole range once.
			let index_range = if dry_run { (range.0, line_end) } else { range };

			if let Some((end, content)) =
				code_span(self.src(), position, run_end, line_end, index_range, &mut scratch.backticks)
			{
				let node = RawNode::new(NodeKind::Code, Span::new(content.0, content.1));

				return Some(Hit::Atom { end, node, content: None, forbidden_in_links: false });
			}
		}

		Some(Hit::Skip(run_end))
	}

	fn angle_atom(&self, position: usize, line_end: usize) -> Option<Hit> {
		let features = self.options.features;
		let (end, token) = atoms::angle_token(self.src(), position, line_end)?;
		let mention = |kind: MentionKind, id: (usize, usize)| {
			let mut node = RawNode::new(NodeKind::Mention, Span::new(id.0, id.1));

			node.aux = kind as u16;
			node.a = Span::new(id.0, id.1);
			node
		};
		let (node, forbidden_in_links) = match token {
			AngleToken::User { id } if features.contains(Features::MENTIONS) => (mention(MentionKind::User, id), true),
			AngleToken::Role { id } if features.contains(Features::MENTIONS) => (mention(MentionKind::Role, id), true),
			AngleToken::Channel { id } if features.contains(Features::MENTIONS) => {
				(mention(MentionKind::Channel, id), true)
			}
			AngleToken::Command { name, id } if features.contains(Features::MENTIONS) => {
				let mut node = mention(MentionKind::Command, id);

				node.inner = Span::new(name.0, name.1);
				(node, true)
			}
			AngleToken::CustomEmoji { name, id, animated } if features.contains(Features::CUSTOM_EMOJI) => {
				let mut node = RawNode::new(NodeKind::Emoji, Span::new(name.0, name.1));

				node.aux = EMOJI_CUSTOM;
				node.a = Span::new(id.0, id.1);

				if animated {
					node.flags |= FLAG_ANIMATED;
				}

				(node, false)
			}
			AngleToken::Timestamp { value, format } if features.contains(Features::TIMESTAMPS) => {
				let mut node = RawNode::new(NodeKind::Timestamp, Span::new(value.0, value.1));

				node.aux = format as u16;
				node.a = Span::new(value.0, value.1);
				(node, false)
			}
			AngleToken::Autolink { url } if features.contains(Features::URLS) => {
				(link_node(LinkKind::Autolink, url), true)
			}
			_ => return None,
		};

		Some(Hit::Atom { end, node, content: None, forbidden_in_links })
	}

	fn custom_atom(&mut self, scratch: &mut Scratch, position: usize, line_end: usize) -> Option<Hit> {
		if self.fuel <= 0 {
			return None;
		}

		let rules = self.rules;
		let byte = self.src()[position];

		for rule in &rules.inline {
			if !rule.triggers[byte as usize] {
				continue;
			}

			let limit = char_floor(self.src(), line_end.min(position + rule.max_len));
			let window = self.store.text(Span::new(position, limit));

			self.fuel -= (limit - position) as i64;
			scratch.captures.clear();

			let Some(found) = rule.rule.scan(window, &mut scratch.captures) else {
				continue;
			};

			if found.end == 0 || found.end > window.len() {
				continue;
			}

			let end = position + found.end;
			let mut node = RawNode::new(NodeKind::Custom, Span::new(position, end));
			let first_capture = self.captures.len();

			node.aux = rule.name as u16;
			self.captures.extend(scratch.captures.iter().map(|capture| {
				capture
					.as_ref()
					.map_or(Span::NONE, |capture| Span::new(position + capture.start, position + capture.end))
			}));
			node.a = Span::new(first_capture, self.captures.len());

			let content = found.content.map(|content| {
				node.flags |= FLAG_HAS_CONTENT;
				node.inner = Span::new(position + content.start, position + content.end);
				((position + content.start) as u32, (position + content.end) as u32)
			});

			return Some(Hit::Atom { end, node, content, forbidden_in_links: false });
		}

		None
	}

	fn tokenize(&mut self, scratch: &mut Scratch, start: usize, end: usize, code_blocks: bool) {
		let features = self.options.features;
		let mut position = start;
		let mut text_start = start;

		if features.contains(Features::URLS) {
			self.find_url_starts(scratch, start, end);
		}

		let mut next_url = scratch.url_starts.first().map_or(usize::MAX, |&url| url as usize);

		while position < end {
			let byte = self.src()[position];

			if !self.rules.special[byte as usize] && position < next_url {
				position += 1;
				continue;
			}

			// Links, code spans and other atoms jump past the URL starts inside them.
			if next_url < position {
				let next_index = scratch.url_starts.partition_point(|&url| (url as usize) < position);

				next_url = scratch.url_starts.get(next_index).map_or(usize::MAX, |&url| url as usize);
			}

			let url_candidate = position == next_url;

			if url_candidate {
				let next_index = scratch.url_starts.partition_point(|&url| (url as usize) <= position);

				next_url = scratch.url_starts.get(next_index).map_or(usize::MAX, |&url| url as usize);
			}

			if byte == b'\n' {
				scratch.bracket_stack.clear();
				position += 1;
				continue;
			}

			let hit = if self.rules.atom_start[byte as usize] || url_candidate {
				let line_end = self.line_end(scratch, position, end);

				self.atom_at(
					scratch,
					position,
					(start, end),
					line_end,
					AtomMode { code_blocks, dry_run: false, url_candidate },
				)
			} else {
				None
			};

			match hit {
				Some(Hit::Escape(escape_end)) => {
					push_text(scratch, text_start, position);
					push_text(scratch, position + 1, escape_end);
					position = escape_end;
					text_start = position;
					continue;
				}
				Some(Hit::Skip(skip_end)) => {
					position = skip_end;
					continue;
				}
				Some(Hit::Atom { end: atom_end, node, content, forbidden_in_links }) => {
					// A code block is a block of its own: the line breaks
					// around it would render as extra blank lines.
					let is_code_block = node.kind == NodeKind::CodeBlock;
					let text_end = if is_code_block && position > text_start && self.src()[position - 1] == b'\n' {
						position - 1
					} else {
						position
					};

					push_text(scratch, text_start, text_end);
					scratch.items.push(Item::Atom(scratch.atoms.len() as u32));
					scratch.atoms.push(Atom { node, span: Span::new(position, atom_end), content });
					scratch.forbidden += forbidden_in_links as u32;
					position = atom_end;
					text_start = if is_code_block && position < end && self.src()[position] == b'\n' {
						position + 1
					} else {
						position
					};
					continue;
				}
				None => {}
			}

			let slot = match byte {
				b'*' if features.contains(Features::BOLD) || features.contains(Features::ITALIC) => {
					Some((SLOT_STAR, 1))
				}
				b'_' if features.contains(Features::UNDERLINE) || features.contains(Features::ITALIC) => {
					Some((SLOT_UNDERSCORE, 1))
				}
				b'~' if features.contains(Features::STRIKETHROUGH) => Some((SLOT_TILDE, 2)),
				b'|' if features.contains(Features::SPOILERS) => Some((SLOT_PIPE, 2)),
				_ if features.contains(Features::CUSTOM_RULES) && self.rules.delimiter_slot[byte as usize] != 0 => {
					let slot = self.rules.delimiter_slot[byte as usize] - 1;

					Some((slot, self.rules.delimiters[(slot - FIRST_CUSTOM_SLOT) as usize].width as u32))
				}
				_ => None,
			};

			if let Some((slot, width)) = slot {
				let run_end = crate::chars::skip_byte(self.src(), position, end, byte);

				if run_end - position >= width as usize {
					push_text(scratch, text_start, position);
					self.push_run(scratch, slot, position, run_end, (start, end));
					text_start = run_end;
				}

				position = run_end;
				continue;
			}

			// `![`: the `!` is still pending text, so an escaped `\!` or one that ended a token isn't an image.
			if byte == b'['
				&& position > text_start
				&& self.src()[position - 1] == b'!'
				&& features.contains(Features::IMAGES)
				&& self.fuel > 0
			{
				let bang = position - 1;
				let line_end = self.line_end(scratch, position, end);

				if let Some(found) = image(self.src(), bang, line_end) {
					let mut node = RawNode::new(NodeKind::Image, Span::new(found.alt.0, found.alt.1));

					node.a = Span::new(found.url.0, found.url.1);
					self.fuel -= (found.end - bang) as i64;
					push_text(scratch, text_start, bang);
					scratch.items.push(Item::Atom(scratch.atoms.len() as u32));
					scratch.atoms.push(Atom { node, span: Span::new(bang, found.end), content: None });
					position = found.end;
					text_start = position;
					continue;
				}
			}

			match byte {
				b'[' if features.contains(Features::MASKED_LINKS) => {
					push_text(scratch, text_start, position);

					let bracket = scratch.brackets.len() as u32;

					scratch.items.push(Item::Open(bracket));
					scratch.brackets.push(Bracket {
						position: position as u32,
						run_floor: scratch.last_run,
						forbidden_before: scratch.forbidden,
						active: true,
						link: NONE,
					});
					scratch.bracket_stack.push(bracket);
					text_start = position + 1;
				}
				b']' => {
					let line_end = self.line_end(scratch, position, end);

					if let Some(link_end) = self.close_bracket(scratch, position, line_end) {
						push_text(scratch, text_start, position);
						scratch.items.push(Item::Close(scratch.links.len() as u32 - 1));
						position = link_end;
						text_start = position;
						continue;
					}
				}
				_ => {}
			}

			position += 1;
		}

		push_text(scratch, text_start, end);
	}

	/// CommonMark's `*`/`_` rules: a run opens when left-flanking and closes
	/// when right-flanking, and `_` may not do either inside a word.
	fn flanking(&self, slot: u8, start: usize, end: usize, range: (usize, usize)) -> (bool, bool) {
		let src = self.src();
		let before = if start == range.0 {
			b'\n' as u32
		} else if src[start - 1] < 0x80 {
			src[start - 1] as u32
		} else {
			decode_at(src, prev_char_start(src, start))
		};
		let after = if end == range.1 { b'\n' as u32 } else { decode_at(src, end) };
		let (before_space, after_space) = (is_whitespace(before), is_whitespace(after));
		let (before_punct, after_punct) = (is_punctuation(before), is_punctuation(after));
		let left_flanking = !after_space && (!after_punct || before_space || before_punct);
		let right_flanking = !before_space && (!before_punct || after_space || after_punct);

		if slot == SLOT_STAR {
			(left_flanking, right_flanking)
		} else {
			(left_flanking && (!right_flanking || before_punct), right_flanking && (!left_flanking || after_punct))
		}
	}

	/// Records where URL schemes start, found through their `://` with a
	/// SIMD search, so common letters like `h` and `s` stay on the fast path.
	fn find_url_starts(&self, scratch: &mut Scratch, start: usize, end: usize) {
		let src = self.src();

		let mut from = start;

		while let Some(offset) = find_short(&src[from..end], b"://") {
			let separator = from + offset;

			from = separator + 3;

			for scheme_len in [5, 4] {
				if separator >= start + scheme_len {
					let scheme_start = separator - scheme_len;

					if could_start_url(src, scheme_start, start) {
						scratch.url_starts.push(scheme_start as u32);
						break;
					}
				}
			}
		}
	}

	fn push_run(&mut self, scratch: &mut Scratch, slot: u8, start: usize, end: usize, range: (usize, usize)) {
		// `**` pairs like `~~` and `||` so `** a **` still bolds; a lone `*` keeps the flanking rules
		// so arithmetic like `a * b * c` stays text.
		let ignores_flanking = slot > SLOT_UNDERSCORE || (slot == SLOT_STAR && end - start >= 2);
		let (can_open, can_close) =
			if ignores_flanking { (true, true) } else { self.flanking(slot, start, end, range) };

		if !can_open && !can_close {
			scratch.items.push(Item::Text { start: start as u32, end: end as u32 });
			return;
		}

		let index = scratch.runs.len() as u32;

		if scratch.last_run != NONE {
			scratch.runs[scratch.last_run as usize].next = index;
		} else {
			scratch.first_run = index;
		}

		scratch.runs.push(Run {
			start: start as u32,
			len: (end - start) as u32,
			slot,
			can_open,
			can_close,
			remaining: (end - start) as u32,
			prev: scratch.last_run,
			next: NONE,
			close_first: 0,
			close_count: 0,
			open_head: NONE,
			opened: 0,
		});
		scratch.items.push(Item::Run(index));
		scratch.last_run = index;
	}

	/// Tries to close the innermost open bracket as `[text](url)`. Returns
	/// the link's end on success.
	fn close_bracket(&mut self, scratch: &mut Scratch, position: usize, line_end: usize) -> Option<usize> {
		let &top = scratch.bracket_stack.last()?;

		scratch.bracket_stack.pop();

		let bracket = scratch.brackets[top as usize];

		if !bracket.active || self.fuel <= 0 {
			return None;
		}

		let (link_end, url) = link_destination(self.src(), position + 1, line_end)?;

		self.fuel -= (link_end - position) as i64;

		let text_start = bracket.position as usize + 1;
		let has_text = self.src()[text_start..position].iter().any(|&byte| !matches!(byte, b' ' | b'\t'));

		if !has_text || scratch.forbidden != bracket.forbidden_before {
			return None;
		}

		self.process_emphasis(scratch, bracket.run_floor);

		for &open in &scratch.bracket_stack {
			scratch.brackets[open as usize].active = false;
		}

		scratch.brackets[top as usize].link = scratch.links.len() as u32;
		scratch.links.push(Link { close_start: position as u32, end: link_end as u32, url: Span::new(url.0, url.1) });
		Some(link_end)
	}

	/// CommonMark's `process_emphasis` over the runs above `floor`.
	fn process_emphasis(&mut self, scratch: &mut Scratch, floor: u32) {
		// A lone run cannot pair; at the end of the range there is nothing to wait for.
		if floor == NONE && scratch.runs.len() < 2 {
			if let Some(run) = scratch.runs.first_mut() {
				run.prev = NONE;
				run.next = NONE;
			}

			scratch.first_run = NONE;
			scratch.last_run = NONE;
			return;
		}

		let features = self.options.features;
		let slots = FIRST_CUSTOM_SLOT as usize + self.rules.delimiters.len();
		let mut openers_floor = core::mem::take(&mut scratch.openers_floor);

		openers_floor.clear();
		openers_floor.resize(slots * 6, floor);

		let mut closer = first_run_after(scratch, floor);

		while closer != NONE {
			let current = scratch.runs[closer as usize];

			if !current.can_close || current.remaining == 0 {
				closer = current.next;
				continue;
			}

			let rule_of_three = current.slot <= SLOT_UNDERSCORE;
			let floor_index = current.slot as usize * 6
				+ if rule_of_three { current.can_open as usize * 3 + (current.len % 3) as usize } else { 0 };
			// A `*` or `**` closer (and `_` twins) prefers an opener of its own
			// width over a nearer one of the other width, so a stray `*`
			// inside bold stays literal instead of splitting the bold. Wider
			// closers can close both and take the nearest opener.
			let prefer_width = rule_of_three && current.remaining <= 2;
			let mut opener = current.prev;
			let mut found = None;
			let mut nearest = None;

			// Floors are run indices, which follow text order, so a floor stays
			// meaningful after its run has been matched and unlinked.
			while opener != NONE && !at_or_below(opener, floor) && !at_or_below(opener, openers_floor[floor_index]) {
				let candidate = scratch.runs[opener as usize];

				if candidate.slot == current.slot && candidate.can_open && candidate.remaining > 0 {
					let odd = rule_of_three
						&& (current.can_open || candidate.can_close)
						&& (candidate.len + current.len).is_multiple_of(3)
						&& !(candidate.len.is_multiple_of(3) && current.len.is_multiple_of(3));

					if !odd
						&& let Some(kind) =
							self.match_kind(current.slot, candidate.remaining, current.remaining, features)
					{
						if !prefer_width || candidate.remaining.min(2) == current.remaining {
							found = Some((opener, kind));
							break;
						}

						nearest = nearest.or(Some((opener, kind)));
					}
				}

				opener = candidate.prev;
			}

			let found = found.or(nearest);

			let Some((opener, (kind, used, rule))) = found else {
				openers_floor[floor_index] = closer.checked_sub(1).unwrap_or(NONE);

				let next = current.next;

				if !current.can_open {
					unlink(scratch, closer);
				}

				closer = next;
				continue;
			};

			let match_index = scratch.matches.len() as u32;

			scratch.matches.push(Match { used, kind, rule, older_open: scratch.runs[opener as usize].open_head });

			{
				let opener_run = &mut scratch.runs[opener as usize];

				opener_run.remaining -= used;
				opener_run.opened += used;
				opener_run.open_head = match_index;
			}

			{
				let closer_run = &mut scratch.runs[closer as usize];

				if closer_run.close_count == 0 {
					closer_run.close_first = match_index;
				}

				closer_run.close_count += 1;
				closer_run.remaining -= used;
			}

			let mut between = scratch.runs[opener as usize].next;

			while between != closer {
				let next = scratch.runs[between as usize].next;

				unlink(scratch, between);
				between = next;
			}

			if scratch.runs[opener as usize].remaining == 0 {
				unlink(scratch, opener);
			}

			if scratch.runs[closer as usize].remaining == 0 {
				let next = scratch.runs[closer as usize].next;

				unlink(scratch, closer);
				closer = next;
			}
		}

		scratch.openers_floor = openers_floor;

		let mut leftover = first_run_after(scratch, floor);

		while leftover != NONE {
			let next = scratch.runs[leftover as usize].next;

			unlink(scratch, leftover);
			leftover = next;
		}
	}

	/// Node kind, chars used and custom rule for a pair of runs, or `None`
	/// when that kind is switched off.
	fn match_kind(
		&self,
		slot: u8,
		opener_remaining: u32,
		closer_remaining: u32,
		features: Features,
	) -> Option<(NodeKind, u32, u16)> {
		let both_double = opener_remaining >= 2 && closer_remaining >= 2;

		match slot {
			SLOT_STAR if both_double => features.contains(Features::BOLD).then_some((NodeKind::Bold, 2, 0)),
			SLOT_UNDERSCORE if both_double => {
				features.contains(Features::UNDERLINE).then_some((NodeKind::Underline, 2, 0))
			}
			SLOT_STAR | SLOT_UNDERSCORE => features.contains(Features::ITALIC).then_some((NodeKind::Italic, 1, 0)),
			SLOT_TILDE => both_double.then_some((NodeKind::Strikethrough, 2, 0)),
			SLOT_PIPE => both_double.then_some((NodeKind::Spoiler, 2, 0)),
			_ => {
				let rule = &self.rules.delimiters[(slot - FIRST_CUSTOM_SLOT) as usize];
				let width = rule.width as u32;

				(opener_remaining >= width && closer_remaining >= width).then_some((
					NodeKind::Custom,
					width,
					rule.name as u16,
				))
			}
		}
	}

	fn emit(&mut self, scratch: &mut Scratch, code_blocks: bool, depth: u16) {
		let mut open_depth = depth;
		let mut mergeable = NONE;

		for index in 0..scratch.items.len() {
			match scratch.items[index] {
				Item::Text { start, end } => self.emit_text(start as usize, end as usize, &mut mergeable),
				Item::Atom(atom) => {
					let Atom { node, span, content } = scratch.atoms[atom as usize];
					let node_index = self.push_node(node, span);

					mergeable = NONE;

					if let Some((content_start, content_end)) = content {
						let (content_start, content_end) = (content_start as usize, content_end as usize);

						// Rule content can nest the same rule again; past the depth
						// limit it stays text instead of recursing further.
						if open_depth < self.options.max_inline_depth {
							self.parse_inline(content_start, content_end, code_blocks, open_depth + 1);
						} else {
							let mut content_text = NONE;

							self.emit_text(content_start, content_end, &mut content_text);
						}

						self.nodes[node_index].subtree = (self.nodes.len() - node_index) as u32;
					}
				}
				Item::Run(run) => {
					let run = scratch.runs[run as usize];
					let mut cursor = run.start as usize;

					for offset in 0..run.close_count {
						let used = scratch.matches[(run.close_first + offset) as usize].used as usize;

						self.close_node(scratch, cursor, cursor + used, &mut open_depth);
						mergeable = NONE;
						cursor += used;
					}

					let open_from = (run.start + run.len - run.opened) as usize;

					self.emit_text(cursor, open_from, &mut mergeable);

					let mut cursor = open_from;
					let mut open_match = run.open_head;

					while open_match != NONE {
						let found = scratch.matches[open_match as usize];
						let used = found.used as usize;

						self.open_node(scratch, found.kind, found.rule, cursor, cursor + used, &mut open_depth);
						mergeable = NONE;
						cursor += used;
						open_match = found.older_open;
					}
				}
				Item::Open(bracket) => {
					let bracket = scratch.brackets[bracket as usize];
					let position = bracket.position as usize;

					if bracket.link == NONE {
						self.emit_text(position, position + 1, &mut mergeable);
					} else {
						self.open_node(
							scratch,
							NodeKind::Link,
							LinkKind::Masked as u16,
							position,
							position + 1,
							&mut open_depth,
						);
						mergeable = NONE;
					}
				}
				Item::Close(link) => {
					let link = scratch.links[link as usize];
					let node = self.close_node(scratch, link.close_start as usize, link.end as usize, &mut open_depth);

					if let Some(node) = node {
						self.nodes[node].a = link.url;
					}

					mergeable = NONE;
				}
			}
		}
	}

	fn open_node(
		&mut self,
		scratch: &mut Scratch,
		kind: NodeKind,
		aux: u16,
		start: usize,
		content_start: usize,
		open_depth: &mut u16,
	) {
		if *open_depth >= self.options.max_inline_depth {
			scratch.emit_stack.push(NONE);
			self.emit_text_raw(start, content_start);
			return;
		}

		let mut node = RawNode::new(kind, Span::new(content_start, content_start));

		node.aux = aux;

		if kind == NodeKind::Custom {
			node.flags |= FLAG_HAS_CONTENT;
			node.a = Span::new(self.captures.len(), self.captures.len());
		}

		let index = self.push_node(node, Span::new(start, start));

		scratch.emit_stack.push(index as u32);
		*open_depth += 1;
	}

	fn close_node(
		&mut self,
		scratch: &mut Scratch,
		content_end: usize,
		end: usize,
		open_depth: &mut u16,
	) -> Option<usize> {
		let index = scratch.emit_stack.pop().unwrap_or(NONE);

		if index == NONE {
			self.emit_text_raw(content_end, end);
			return None;
		}

		let index = index as usize;
		let subtree = (self.nodes.len() - index) as u32;
		let node = &mut self.nodes[index];

		node.subtree = subtree;
		node.inner.end = content_end as u32;
		self.set_span_end(index, end);
		*open_depth -= 1;
		Some(index)
	}

	/// Syntax of flattened formatting is kept as literal text.
	fn emit_text_raw(&mut self, start: usize, end: usize) {
		let mut mergeable = NONE;

		self.emit_text(start, end, &mut mergeable);
	}

	fn emit_text(&mut self, start: usize, end: usize, mergeable: &mut u32) {
		if start >= end {
			return;
		}

		if !self.options.features.contains(Features::UNICODE_EMOJI) || self.src()[start..end].is_ascii() {
			self.push_text_node(start, end, mergeable);
			return;
		}

		let mut cursor = start;

		while let Some((emoji_start, emoji_end)) = next_emoji(self.src(), cursor, end) {
			self.push_text_node(cursor, emoji_start, mergeable);

			let mut node = RawNode::new(NodeKind::Emoji, Span::new(emoji_start, emoji_end));

			node.aux = EMOJI_UNICODE;
			self.push_node(node, Span::new(emoji_start, emoji_end));
			*mergeable = NONE;
			cursor = emoji_end;
		}

		self.push_text_node(cursor, end, mergeable);
	}

	fn push_text_node(&mut self, start: usize, end: usize, mergeable: &mut u32) {
		if start >= end {
			return;
		}

		if *mergeable != NONE && self.nodes[*mergeable as usize].inner.end as usize == start {
			self.nodes[*mergeable as usize].inner.end = end as u32;
			self.set_span_end(*mergeable as usize, end);
			return;
		}

		*mergeable = self.push_node(RawNode::new(NodeKind::Text, Span::new(start, end)), Span::new(start, end)) as u32;
	}
}

/// Cheap filter before the full URL scan: `http`/`steam` at a word start.
#[inline]
fn could_start_url(src: &[u8], position: usize, range_start: usize) -> bool {
	(position == range_start || !src[position - 1].is_ascii_alphanumeric())
		&& src
			.get(position..position + 4)
			.is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"http") || prefix.eq_ignore_ascii_case(b"stea"))
}

fn push_text(scratch: &mut Scratch, start: usize, end: usize) {
	if start < end {
		scratch.items.push(Item::Text { start: start as u32, end: end as u32 });
	}
}

/// First live run after `floor`, found by position so it does not depend
/// on the floor run still being linked.
fn first_run_after(scratch: &Scratch, floor: u32) -> u32 {
	if floor == NONE {
		return scratch.first_run;
	}

	let mut first = NONE;
	let mut run = scratch.last_run;

	while run != NONE && run > floor {
		first = run;
		run = scratch.runs[run as usize].prev;
	}

	first
}

/// Whether `run` is at or before `floor`; `NONE` is no floor.
#[inline(always)]
fn at_or_below(run: u32, floor: u32) -> bool {
	floor != NONE && run <= floor
}

fn unlink(scratch: &mut Scratch, run: u32) {
	let Run { prev, next, .. } = scratch.runs[run as usize];

	if prev != NONE {
		scratch.runs[prev as usize].next = next;
	} else if scratch.first_run == run {
		scratch.first_run = next;
	}

	if next != NONE {
		scratch.runs[next as usize].prev = prev;
	} else if scratch.last_run == run {
		scratch.last_run = prev;
	}

	let removed = &mut scratch.runs[run as usize];

	removed.prev = NONE;
	removed.next = NONE;
}

fn link_node(kind: LinkKind, url: (usize, usize)) -> RawNode {
	let mut node = RawNode::new(NodeKind::Link, Span::new(url.0, url.1));

	node.aux = kind as u16;
	node.a = Span::new(url.0, url.1);
	node
}

const ZWJ: [u8; 3] = [0xE2, 0x80, 0x8D];
const VS16: [u8; 3] = [0xEF, 0xB8, 0x8F];

#[inline]
fn skip_sequence(src: &[u8], at: usize, end: usize, sequence: &[u8; 3]) -> usize {
	if at + 3 <= end && src[at..at + 3] == *sequence { at + 3 } else { at }
}

/// Next emoji sequence in `from..end`: a pictographic char with optional
/// VS16, ZWJ-joined pictographs, and a trailing skin tone modifier.
pub(crate) fn next_emoji(src: &[u8], from: usize, end: usize) -> Option<(usize, usize)> {
	let mut cursor = from;

	while cursor < end {
		let byte = src[cursor];

		if byte < 0xC2 {
			cursor += 1;
			continue;
		}

		let len = char_len_at(src, cursor);

		if !is_emoji_base(decode_at(src, cursor)) {
			cursor += len;
			continue;
		}

		let mut emoji_end = skip_sequence(src, cursor + len, end, &VS16);

		loop {
			let after_joiner = skip_sequence(src, emoji_end, end, &ZWJ);

			if after_joiner == emoji_end || after_joiner >= end || !is_emoji_base(decode_at(src, after_joiner)) {
				break;
			}

			emoji_end = skip_sequence(src, after_joiner + char_len_at(src, after_joiner), end, &VS16);
		}

		if emoji_end < end && src[emoji_end] >= 0xF0 && is_emoji_modifier(decode_at(src, emoji_end)) {
			emoji_end += 4;
		}

		return Some((cursor, emoji_end));
	}

	None
}
