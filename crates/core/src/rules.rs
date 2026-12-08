//! Custom syntax.
//!
//! Three kinds of rules extend the grammar:
//!
//! - [`InlineRule`]: an atomic inline token, tried at positions whose byte is
//!   one of its triggers, before the built-in tokens. It may mark part of its
//!   match as content to be parsed as inline markdown.
//! - [`BlockRule`]: a whole line turned into a block, checked before the
//!   built-in block syntax.
//! - Delimiter rules: a punctuation char repeated `width` times that wraps
//!   inline content like `~~` does (`==highlight==`).
//!
//! Matched rules produce `custom` nodes carrying the rule name and captures.

use core::ops::Range;

/// A rule's match. Ranges are relative to the text handed to the rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleMatch {
	/// End of the match; inline matches start at 0, block matches span the line.
	pub end: usize,
	/// Part of the match to parse as inline markdown.
	pub content: Option<Range<usize>>,
}

pub trait InlineRule: Send + Sync {
	/// Bytes a match can start with. Keep this small: every trigger byte
	/// leaves the tokenizer's fast path.
	fn triggers(&self) -> Vec<u8>;

	/// Longest match the rule can produce; bounds the scan window.
	fn max_len(&self) -> usize {
		256
	}

	/// Matches at the start of `window`, which runs to the end of the line or
	/// `max_len`. Pushes capture groups into `captures`.
	fn scan(&self, window: &str, captures: &mut Vec<Option<Range<usize>>>) -> Option<RuleMatch>;
}

pub trait BlockRule: Send + Sync {
	/// Matches a whole line (without its newline). Matches that stop before
	/// the end of the line are ignored.
	fn scan(&self, line: &str, captures: &mut Vec<Option<Range<usize>>>) -> Option<RuleMatch>;
}

/// Why a rule was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleError {
	InvalidName(String),
	DuplicateName(String),
	InvalidDelimiter(String),
	InvalidPattern(String),
	InvalidSpec(String),
	TooManyRules,
}

impl core::fmt::Display for RuleError {
	fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		match self {
			RuleError::InvalidName(name) => write!(formatter, "invalid rule name `{name}`"),
			RuleError::DuplicateName(name) => write!(formatter, "rule name `{name}` is already taken"),
			RuleError::InvalidDelimiter(reason) => write!(formatter, "invalid delimiter: {reason}"),
			RuleError::InvalidPattern(reason) => write!(formatter, "invalid pattern: {reason}"),
			RuleError::InvalidSpec(reason) => write!(formatter, "invalid rule spec: {reason}"),
			RuleError::TooManyRules => formatter.write_str("too many rules"),
		}
	}
}

impl std::error::Error for RuleError {}

pub(crate) struct InlineEntry {
	pub rule: Box<dyn InlineRule>,
	pub name: usize,
	pub triggers: [bool; 256],
	pub max_len: usize,
}

pub(crate) struct BlockEntry {
	pub rule: Box<dyn BlockRule>,
	pub name: usize,
}

pub(crate) struct DelimiterEntry {
	pub width: u8,
	pub name: usize,
}

/// Bytes that carry built-in meaning and cannot be custom delimiters.
const RESERVED_DELIMITERS: &[u8] = b"\\`*_~|<>[]()#@:-.";
const RESERVED_NAMES: &[&str] = &[
	"text",
	"bold",
	"italic",
	"underline",
	"strikethrough",
	"spoiler",
	"code",
	"codeBlock",
	"link",
	"mention",
	"emoji",
	"timestamp",
	"paragraph",
	"heading",
	"subtext",
	"blockQuote",
	"list",
	"listItem",
	"empty",
	"custom",
	"image",
	"alert",
];
/// Custom delimiters take slots after the four built-in ones in a `u8`.
const MAX_DELIMITERS: usize = 64;

/// Compiled rule set shared by every parse.
pub(crate) struct Rules {
	pub inline: Vec<InlineEntry>,
	pub block: Vec<BlockEntry>,
	pub delimiters: Vec<DelimiterEntry>,
	pub names: std::sync::Arc<Vec<String>>,
	/// Bytes the inline tokenizer stops at.
	pub special: [bool; 256],
	/// Bytes that can start an atomic token.
	pub atom_start: [bool; 256],
	pub inline_trigger: [bool; 256],
	/// Custom delimiter slot + 1 per byte, 0 when the byte is not a custom delimiter.
	pub delimiter_slot: [u8; 256],
}

impl Default for Rules {
	fn default() -> Rules {
		let mut rules = Rules {
			inline: Vec::new(),
			block: Vec::new(),
			delimiters: Vec::new(),
			names: Default::default(),
			special: [false; 256],
			atom_start: [false; 256],
			inline_trigger: [false; 256],
			delimiter_slot: [0; 256],
		};

		rules.rebuild_special();
		rules
	}
}

impl Rules {
	fn rebuild_special(&mut self) {
		let mut special = [false; 256];
		let mut atom_start = [false; 256];

		for &byte in b"\\`<@" {
			atom_start[byte as usize] = true;
		}

		for byte in 0..256 {
			atom_start[byte] |= self.inline_trigger[byte];
			special[byte] = atom_start[byte] || self.delimiter_slot[byte] != 0;
		}

		for &byte in b"*_~|[]\n" {
			special[byte as usize] = true;
		}

		self.special = special;
		self.atom_start = atom_start;
	}

	fn claim_name(&mut self, name: &str) -> Result<usize, RuleError> {
		let valid = !name.is_empty()
			&& name.len() <= 64
			&& name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
			&& !RESERVED_NAMES.contains(&name);

		if !valid {
			return Err(RuleError::InvalidName(name.to_owned()));
		}

		if self.names.iter().any(|existing| existing == name) {
			return Err(RuleError::DuplicateName(name.to_owned()));
		}

		if self.names.len() >= u16::MAX as usize {
			return Err(RuleError::TooManyRules);
		}

		std::sync::Arc::make_mut(&mut self.names).push(name.to_owned());
		Ok(self.names.len() - 1)
	}

	pub(crate) fn add_inline(&mut self, name: &str, rule: Box<dyn InlineRule>) -> Result<(), RuleError> {
		let triggers = rule.triggers();

		if triggers.is_empty() {
			return Err(RuleError::InvalidSpec(format!("rule `{name}` has no trigger bytes")));
		}

		let name = self.claim_name(name)?;
		let mut table = [false; 256];

		for byte in triggers {
			table[byte as usize] = true;
			self.inline_trigger[byte as usize] = true;
		}

		let max_len = rule.max_len().max(1);

		self.inline.push(InlineEntry { rule, name, triggers: table, max_len });
		self.rebuild_special();
		Ok(())
	}

	pub(crate) fn add_block(&mut self, name: &str, rule: Box<dyn BlockRule>) -> Result<(), RuleError> {
		let name = self.claim_name(name)?;

		self.block.push(BlockEntry { rule, name });
		Ok(())
	}

	pub(crate) fn add_delimiter(&mut self, name: &str, delimiter: &str) -> Result<(), RuleError> {
		let bytes = delimiter.as_bytes();
		let Some(&byte) = bytes.first() else {
			return Err(RuleError::InvalidDelimiter("empty".into()));
		};

		if bytes.len() > 3 || bytes.iter().any(|&other| other != byte) {
			return Err(RuleError::InvalidDelimiter(format!("`{delimiter}` must repeat one char up to three times")));
		}

		if !byte.is_ascii_punctuation() || RESERVED_DELIMITERS.contains(&byte) {
			return Err(RuleError::InvalidDelimiter(format!("`{}` is not available", byte as char)));
		}

		if self.delimiter_slot[byte as usize] != 0 {
			return Err(RuleError::InvalidDelimiter(format!("`{}` is already a delimiter", byte as char)));
		}

		if self.delimiters.len() >= MAX_DELIMITERS {
			return Err(RuleError::TooManyRules);
		}

		let name = self.claim_name(name)?;

		self.delimiter_slot[byte as usize] = crate::inline::FIRST_CUSTOM_SLOT + self.delimiters.len() as u8 + 1;
		self.delimiters.push(DelimiterEntry { width: bytes.len() as u8, name });
		self.rebuild_special();
		Ok(())
	}
}

#[cfg(feature = "regex")]
pub use self::pattern::{BlockPattern, InlinePattern};

#[cfg(feature = "regex")]
mod pattern {
	use super::{BlockRule, InlineRule, RuleError, RuleMatch};
	use core::ops::Range;
	use regex_lite::Regex;

	/// Compiles `pattern` anchored at the start of the text it runs on.
	fn compile(pattern: &str, case_insensitive: bool) -> Result<Regex, RuleError> {
		let flags = if case_insensitive { "(?i)" } else { "" };

		Regex::new(&format!("{flags}^(?:{pattern})")).map_err(|error| RuleError::InvalidPattern(error.to_string()))
	}

	fn check_group(regex: &Regex, content: Option<usize>) -> Result<(), RuleError> {
		match content {
			Some(group) if group == 0 || group >= regex.captures_len() => {
				Err(RuleError::InvalidSpec(format!("content group {group} does not exist")))
			}
			_ => Ok(()),
		}
	}

	/// Bytes a pattern can start with, read from its leading literal: a plain
	/// or escaped char, a simple ASCII class, or either inside leading
	/// groups. `None` when the start is anything more complex.
	pub(crate) fn leading_bytes(pattern: &str, case_insensitive: bool) -> Option<Vec<u8>> {
		let mut rest = pattern.trim_start_matches('^');

		loop {
			if let Some(inner) = rest.strip_prefix("(?:") {
				rest = inner;
			} else if rest.starts_with("(?") {
				return None;
			} else if let Some(inner) = rest.strip_prefix('(') {
				rest = inner;
			} else {
				break;
			}
		}

		let mut chars = rest.chars();
		let mut bytes: Vec<u8> = match chars.next()? {
			'\\' => {
				let escaped = chars.next()?;

				if !escaped.is_ascii_punctuation() {
					return None;
				}

				vec![escaped as u8]
			}
			'[' => {
				let class: String = chars.by_ref().take_while(|&char| char != ']').collect();

				if class.is_empty() || class.starts_with('^') || !class.is_ascii() || class.contains('\\') {
					return None;
				}

				let class = class.as_bytes();
				let mut bytes = Vec::new();
				let mut index = 0;

				while index < class.len() {
					if index + 2 < class.len() && class[index + 1] == b'-' {
						bytes.extend(class[index]..=class[index + 2]);
						index += 3;
					} else {
						bytes.push(class[index]);
						index += 1;
					}
				}

				bytes
			}
			char if "().|*+?{}$".contains(char) => return None,
			char => {
				let mut buffer = [0; 4];

				vec![char.encode_utf8(&mut buffer).as_bytes()[0]]
			}
		};

		if chars.next().is_some_and(|char| matches!(char, '?' | '*')) || rest.contains('|') && !rest.starts_with('[') {
			return None;
		}

		if case_insensitive {
			let folded: Vec<u8> =
				bytes.iter().flat_map(|byte| [byte.to_ascii_lowercase(), byte.to_ascii_uppercase()]).collect();

			bytes = folded;
		}

		bytes.sort_unstable();
		bytes.dedup();
		Some(bytes)
	}

	fn run(regex: &Regex, text: &str, captures: &mut Vec<Option<Range<usize>>>) -> Option<usize> {
		let found = regex.captures(text)?;

		captures.extend(found.iter().map(|group| group.map(|group| group.range())));
		Some(found.get(0)?.end())
	}

	/// Inline rule backed by a regex anchored at the trigger position.
	pub struct InlinePattern {
		regex: Regex,
		content: Option<usize>,
		max_len: usize,
		triggers: Vec<u8>,
	}

	impl InlinePattern {
		/// `triggers` overrides the bytes derived from the pattern's leading literal.
		pub fn new(
			pattern: &str,
			content: Option<usize>,
			max_len: usize,
			case_insensitive: bool,
			triggers: Option<Vec<u8>>,
		) -> Result<Self, RuleError> {
			let regex = compile(pattern, case_insensitive)?;

			check_group(&regex, content)?;

			let triggers = triggers.or_else(|| leading_bytes(pattern, case_insensitive)).ok_or_else(|| {
				RuleError::InvalidSpec(
					"pattern does not start with a literal; list its first chars in `triggers`".into(),
				)
			})?;

			Ok(InlinePattern { regex, content, max_len, triggers })
		}
	}

	impl InlineRule for InlinePattern {
		fn triggers(&self) -> Vec<u8> {
			self.triggers.clone()
		}

		fn max_len(&self) -> usize {
			self.max_len
		}

		fn scan(&self, window: &str, captures: &mut Vec<Option<Range<usize>>>) -> Option<RuleMatch> {
			let end = run(&self.regex, window, captures)?;
			let content = self.content.and_then(|group| captures.get(group).cloned().flatten());

			Some(RuleMatch { end, content })
		}
	}

	/// Block rule backed by a regex that must match a whole line.
	pub struct BlockPattern {
		regex: Regex,
		content: Option<usize>,
	}

	impl BlockPattern {
		pub fn new(pattern: &str, content: Option<usize>, case_insensitive: bool) -> Result<Self, RuleError> {
			let regex = compile(&format!("(?:{pattern})$"), case_insensitive)?;

			check_group(&regex, content)?;
			Ok(BlockPattern { regex, content })
		}
	}

	impl BlockRule for BlockPattern {
		fn scan(&self, line: &str, captures: &mut Vec<Option<Range<usize>>>) -> Option<RuleMatch> {
			let end = run(&self.regex, line, captures)?;
			let content = self.content.and_then(|group| captures.get(group).cloned().flatten());

			Some(RuleMatch { end, content })
		}
	}

	#[cfg(test)]
	mod tests {
		use super::*;

		#[test]
		fn derives_trigger_bytes_from_leading_literals() {
			assert_eq!(leading_bytes("</[a-z]+>", false), Some(vec![b'<']));
			assert_eq!(leading_bytes("(#)([A-Z]+)", false), Some(vec![b'#']));
			assert_eq!(leading_bytes("\\{\\{(.+?)\\}\\}", false), Some(vec![b'{']));
			assert_eq!(leading_bytes("[ab]x", false), Some(vec![b'a', b'b']));
			assert_eq!(leading_bytes("ab", true), Some(vec![b'A', b'a']));
			assert_eq!(leading_bytes("a?b", false), None);
			assert_eq!(leading_bytes("\\w+", false), None);
			assert_eq!(leading_bytes("a|b", false), None);
		}

		#[test]
		fn inline_pattern_is_anchored() {
			let rule = InlinePattern::new("\\$\\{([a-z]+)\\}", Some(1), 64, false, None).unwrap();
			let mut captures = Vec::new();

			assert_eq!(rule.scan("${name} rest", &mut captures), Some(RuleMatch { end: 7, content: Some(2..6) }));
			captures.clear();
			assert_eq!(rule.scan("x${name}", &mut captures), None);
		}
	}
}
