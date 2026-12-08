//! Flat pre-order AST.
//!
//! Every node stores the size of its subtree, so children are found by
//! jumping forward and a whole document encodes in one linear pass.

use crate::input::Store;
use crate::session::Reusable;
use std::sync::Arc;

/// Byte range inside a [`Document`]'s store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
	pub start: u32,
	pub end: u32,
}

impl Span {
	pub(crate) const NONE: Span = Span { start: u32::MAX, end: u32::MAX };

	#[inline(always)]
	pub(crate) fn new(start: usize, end: usize) -> Span {
		Span { start: start as u32, end: end as u32 }
	}

	#[inline(always)]
	pub(crate) fn is_none(self) -> bool {
		self.start == u32::MAX
	}

	#[inline(always)]
	pub(crate) fn range(self) -> core::ops::Range<usize> {
		self.start as usize..self.end as usize
	}
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
	Text = 0,
	Bold = 1,
	Italic = 2,
	Underline = 3,
	Strikethrough = 4,
	Spoiler = 5,
	Code = 6,
	CodeBlock = 7,
	Link = 8,
	Mention = 9,
	Emoji = 10,
	Timestamp = 11,
	Custom = 12,
	Image = 13,
	Paragraph = 20,
	Heading = 21,
	Subtext = 22,
	BlockQuote = 23,
	List = 24,
	ListItem = 25,
	Empty = 26,
	CustomBlock = 27,
	Table = 28,
	TableRow = 29,
	TableCell = 30,
	Alert = 31,
}

impl NodeKind {
	/// The `type` nodes carry in JSON and JS output.
	pub fn name(self) -> &'static str {
		match self {
			NodeKind::Text => "text",
			NodeKind::Bold => "bold",
			NodeKind::Italic => "italic",
			NodeKind::Underline => "underline",
			NodeKind::Strikethrough => "strikethrough",
			NodeKind::Spoiler => "spoiler",
			NodeKind::Code => "code",
			NodeKind::CodeBlock => "codeBlock",
			NodeKind::Link => "link",
			NodeKind::Mention => "mention",
			NodeKind::Emoji => "emoji",
			NodeKind::Timestamp => "timestamp",
			NodeKind::Custom | NodeKind::CustomBlock => "custom",
			NodeKind::Image => "image",
			NodeKind::Paragraph => "paragraph",
			NodeKind::Heading => "heading",
			NodeKind::Subtext => "subtext",
			NodeKind::BlockQuote => "blockQuote",
			NodeKind::List => "list",
			NodeKind::ListItem => "listItem",
			NodeKind::Empty => "empty",
			NodeKind::Table => "table",
			NodeKind::TableRow => "tableRow",
			NodeKind::TableCell => "tableCell",
			NodeKind::Alert => "alert",
		}
	}
}

pub(crate) const FLAG_HAS_LANG: u8 = 1;
pub(crate) const FLAG_ORDERED: u8 = 1;
pub(crate) const FLAG_ANIMATED: u8 = 1;
pub(crate) const FLAG_HAS_CONTENT: u8 = 1;

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
	/// A bare URL found in text.
	Url = 0,
	/// `<https://…>`: a link that should not unfurl.
	Autolink = 1,
	/// `[text](https://…)`
	Masked = 2,
}

impl LinkKind {
	pub fn name(self) -> &'static str {
		match self {
			LinkKind::Url => "url",
			LinkKind::Autolink => "autolink",
			LinkKind::Masked => "masked",
		}
	}
}

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MentionKind {
	User = 0,
	Role = 1,
	Channel = 2,
	Everyone = 3,
	Here = 4,
	Command = 5,
}

impl MentionKind {
	pub fn name(self) -> &'static str {
		match self {
			MentionKind::User => "user",
			MentionKind::Role => "role",
			MentionKind::Channel => "channel",
			MentionKind::Everyone => "everyone",
			MentionKind::Here => "here",
			MentionKind::Command => "command",
		}
	}
}

/// An alert's kind, from its `[!KIND]` marker.
#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertKind {
	Note = 0,
	Tip = 1,
	Important = 2,
	Warning = 3,
	Caution = 4,
	Danger = 5,
}

impl AlertKind {
	/// Every kind, in `aux` order.
	pub const ALL: [AlertKind; 6] = [
		AlertKind::Note,
		AlertKind::Tip,
		AlertKind::Important,
		AlertKind::Warning,
		AlertKind::Caution,
		AlertKind::Danger,
	];

	pub fn name(self) -> &'static str {
		match self {
			AlertKind::Note => "note",
			AlertKind::Tip => "tip",
			AlertKind::Important => "important",
			AlertKind::Warning => "warning",
			AlertKind::Caution => "caution",
			AlertKind::Danger => "danger",
		}
	}
}

pub(crate) fn alert_kind(aux: u16) -> AlertKind {
	AlertKind::ALL.get(aux as usize).copied().unwrap_or(AlertKind::Note)
}

pub(crate) const EMOJI_UNICODE: u16 = 0;
pub(crate) const EMOJI_CUSTOM: u16 = 1;

#[derive(Clone, Copy, Debug)]
pub(crate) struct RawNode {
	pub kind: NodeKind,
	pub flags: u8,
	/// Heading level, link/mention/emoji variant, timestamp format or custom rule slot.
	pub aux: u16,
	/// Number of nodes in this subtree, including itself.
	pub subtree: u32,
	/// Content: the children's range, or the string payload.
	pub inner: Span,
	pub a: Span,
}

impl RawNode {
	#[inline(always)]
	pub(crate) fn new(kind: NodeKind, inner: Span) -> RawNode {
		RawNode { kind, flags: 0, aux: 0, subtree: 1, inner, a: Span::NONE }
	}
}

/// Parse result. Read it through [`Document::children`] or one of the encoders.
#[derive(Default)]
pub struct Document {
	pub(crate) store: Store,
	pub(crate) nodes: Vec<RawNode>,
	/// Whole-construct span of each node, when parsed with `Options::positions`.
	pub(crate) spans: Vec<Span>,
	/// Custom rule captures; `Span::NONE` marks a group that did not take part.
	pub(crate) captures: Vec<Span>,
	pub(crate) rule_names: Arc<Vec<String>>,
	pub(crate) reusable: Reusable,
}

impl Document {
	/// Top-level blocks.
	pub fn children(&self) -> Children<'_> {
		Children { doc: self, index: 0, end: self.nodes.len() as u32 }
	}

	pub fn node_count(&self) -> usize {
		self.nodes.len()
	}

	#[inline(always)]
	pub(crate) fn text(&self, span: Span) -> &str {
		self.store.text(span)
	}

	/// The whole construct's span; its content span without positions.
	#[inline(always)]
	pub(crate) fn span_of(&self, index: usize) -> Span {
		self.spans.get(index).copied().unwrap_or(self.nodes[index].inner)
	}
}

#[derive(Clone, Copy)]
pub struct NodeRef<'a> {
	doc: &'a Document,
	index: u32,
}

pub struct Children<'a> {
	doc: &'a Document,
	index: u32,
	end: u32,
}

impl<'a> Iterator for Children<'a> {
	type Item = NodeRef<'a>;

	fn next(&mut self) -> Option<NodeRef<'a>> {
		if self.index >= self.end {
			return None;
		}

		let node = NodeRef { doc: self.doc, index: self.index };

		self.index += self.doc.nodes[self.index as usize].subtree;
		Some(node)
	}
}

/// Typed view of a node's payload. Containers expose their content through
/// [`NodeRef::children`]: list items are [`NodeData::ListItem`] children,
/// table rows (header first) are [`NodeData::TableRow`] children, and a
/// row's cells are [`NodeData::TableCell`] children.
#[derive(Debug, PartialEq)]
pub enum NodeData<'a> {
	Text(&'a str),
	Bold,
	Italic,
	Underline,
	Strikethrough,
	Spoiler,
	Code(&'a str),
	CodeBlock {
		lang: Option<&'a str>,
		content: &'a str,
	},
	Link {
		kind: LinkKind,
		url: &'a str,
	},
	Mention {
		kind: MentionKind,
		id: Option<&'a str>,
		name: Option<&'a str>,
	},
	UnicodeEmoji(&'a str),
	CustomEmoji {
		id: &'a str,
		name: &'a str,
		animated: bool,
	},
	Timestamp {
		timestamp: &'a str,
		format: char,
	},
	Custom {
		rule: &'a str,
		captures: Vec<Option<&'a str>>,
		has_content: bool,
	},
	/// `![alt](url)`. The source is kept as written; the renderer decides what it may load.
	Image {
		alt: &'a str,
		url: &'a str,
	},
	Paragraph,
	Heading {
		level: u8,
	},
	Subtext,
	BlockQuote,
	List {
		ordered: bool,
		start: Option<&'a str>,
	},
	ListItem,
	Empty,
	/// `align` has one byte per column: `l`, `c`, `r`, or `-` for none.
	Table {
		align: &'a str,
	},
	TableRow,
	TableCell,
	/// A quote marked `[!KIND]`; its blocks are its children.
	Alert {
		kind: AlertKind,
	},
}

impl<'a> NodeRef<'a> {
	#[inline(always)]
	fn raw(&self) -> &'a RawNode {
		&self.doc.nodes[self.index as usize]
	}

	pub fn kind(&self) -> NodeKind {
		self.raw().kind
	}

	pub fn children(&self) -> Children<'a> {
		Children { doc: self.doc, index: self.index + 1, end: self.index + self.raw().subtree }
	}

	/// Byte range of the whole construct in the parsed input. Needs
	/// [`crate::Options::positions`].
	pub fn source_range(&self) -> Option<core::ops::Range<usize>> {
		self.doc.spans.get(self.index as usize).map(|&span| self.doc.store.resolve_range(span))
	}

	/// Byte range of the construct's content in the parsed input.
	pub fn content_range(&self) -> core::ops::Range<usize> {
		self.doc.store.resolve_range(self.raw().inner)
	}

	pub fn data(&self) -> NodeData<'a> {
		let raw = self.raw();
		let doc = self.doc;
		let optional = |span: Span| if span.is_none() { None } else { Some(doc.text(span)) };

		match raw.kind {
			NodeKind::Text => NodeData::Text(doc.text(raw.inner)),
			NodeKind::Bold => NodeData::Bold,
			NodeKind::Italic => NodeData::Italic,
			NodeKind::Underline => NodeData::Underline,
			NodeKind::Strikethrough => NodeData::Strikethrough,
			NodeKind::Spoiler => NodeData::Spoiler,
			NodeKind::Code => NodeData::Code(doc.text(raw.inner)),
			NodeKind::CodeBlock => NodeData::CodeBlock { lang: optional(raw.a), content: doc.text(raw.inner) },
			NodeKind::Link => NodeData::Link { kind: link_kind(raw.aux), url: doc.text(raw.a) },
			NodeKind::Mention => {
				let kind = mention_kind(raw.aux);
				let name = (kind == MentionKind::Command).then(|| doc.text(raw.inner));

				NodeData::Mention { kind, id: optional(raw.a), name }
			}
			NodeKind::Emoji if raw.aux == EMOJI_UNICODE => NodeData::UnicodeEmoji(doc.text(raw.inner)),
			NodeKind::Emoji => NodeData::CustomEmoji {
				id: doc.text(raw.a),
				name: doc.text(raw.inner),
				animated: raw.flags & FLAG_ANIMATED != 0,
			},
			NodeKind::Timestamp => NodeData::Timestamp { timestamp: doc.text(raw.a), format: raw.aux as u8 as char },
			NodeKind::Custom | NodeKind::CustomBlock => NodeData::Custom {
				rule: &doc.rule_names[raw.aux as usize],
				captures: doc.captures[raw.a.range()].iter().map(|&span| optional(span)).collect(),
				has_content: raw.flags & FLAG_HAS_CONTENT != 0,
			},
			NodeKind::Image => NodeData::Image { alt: doc.text(raw.inner), url: doc.text(raw.a) },
			NodeKind::Paragraph => NodeData::Paragraph,
			NodeKind::Heading => NodeData::Heading { level: raw.aux as u8 },
			NodeKind::Subtext => NodeData::Subtext,
			NodeKind::BlockQuote => NodeData::BlockQuote,
			NodeKind::List => NodeData::List { ordered: raw.flags & FLAG_ORDERED != 0, start: optional(raw.a) },
			NodeKind::ListItem => NodeData::ListItem,
			NodeKind::Empty => NodeData::Empty,
			NodeKind::Table => NodeData::Table { align: doc.text(raw.a) },
			NodeKind::TableRow => NodeData::TableRow,
			NodeKind::TableCell => NodeData::TableCell,
			NodeKind::Alert => NodeData::Alert { kind: alert_kind(raw.aux) },
		}
	}
}

pub(crate) fn link_kind(aux: u16) -> LinkKind {
	match aux {
		0 => LinkKind::Url,
		1 => LinkKind::Autolink,
		_ => LinkKind::Masked,
	}
}

pub(crate) fn mention_kind(aux: u16) -> MentionKind {
	match aux {
		0 => MentionKind::User,
		1 => MentionKind::Role,
		2 => MentionKind::Channel,
		3 => MentionKind::Everyone,
		4 => MentionKind::Here,
		_ => MentionKind::Command,
	}
}
