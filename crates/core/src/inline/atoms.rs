//! Scanners for atomic inline tokens: syntax whose extent is fixed the moment
//! it is recognized and whose inside is never parsed for delimiters.

use crate::chars::{char_len_at, decode_at, find_short, is_whitespace, skip_byte, skip_digits};
use crate::memo::{Forward, NOT_FOUND};
use std::collections::BTreeMap;

/// Longest snowflake-style id accepted in mentions and custom emoji.
const MAX_ID_DIGITS: usize = 20;
const MAX_EMOJI_NAME: usize = 32;
const MAX_COMMAND_PART: usize = 32;
const MAX_URL_LEN: usize = 4096;
const MAX_TITLE_LEN: usize = 1024;
const MAX_LANG_LEN: usize = 32;
/// Largest |seconds| a JS `Date` can represent.
const MAX_TIMESTAMP: u64 = 8_640_000_000_000;

#[inline]
pub(crate) fn is_word_byte(byte: u8) -> bool {
	byte.is_ascii_alphanumeric() || byte == b'_'
}

/// `\` followed by ASCII punctuation. Returns the escape's end.
#[inline]
pub(crate) fn escape(src: &[u8], position: usize, end: usize) -> Option<usize> {
	(position + 1 < end && src[position + 1].is_ascii_punctuation()).then_some(position + 2)
}

pub(crate) struct CodeBlockAtom {
	pub end: usize,
	pub lang: Option<(usize, usize)>,
	pub content: (usize, usize),
}

fn is_lang_byte(byte: u8) -> bool {
	byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'+' | b'-' | b'.' | b'#')
}

/// ```` ```lang\ncontent``` ````: the first three backticks open, the next
/// three close. Leading and trailing newlines of the content are dropped and
/// something must remain.
pub(crate) fn code_block(
	src: &[u8],
	position: usize,
	region_end: usize,
	fences: &mut Forward,
) -> Option<CodeBlockAtom> {
	let body = position + 3;
	let close =
		fences.get(body, |from| find_short(&src[from..region_end], b"```").map_or(NOT_FOUND, |offset| from + offset));

	if close == NOT_FOUND {
		return None;
	}

	let lang_end = {
		let mut cursor = body;

		while cursor < close && cursor - body < MAX_LANG_LEN && is_lang_byte(src[cursor]) {
			cursor += 1;
		}

		cursor
	};
	let has_lang_line = lang_end > body && lang_end < close && src[lang_end] == b'\n';
	let content_from = if has_lang_line { lang_end + 1 } else { body };
	let content_start = skip_byte(src, content_from, close, b'\n');
	let mut content_end = close;

	while content_end > content_start && src[content_end - 1] == b'\n' {
		content_end -= 1;
	}

	if content_start == content_end {
		return None;
	}

	Some(CodeBlockAtom {
		end: close + 3,
		lang: has_lang_line.then_some((body, lang_end)),
		content: (content_start, content_end),
	})
}

/// Maximal backtick runs of one inline range, indexed by length once a
/// forward scan for a closer has failed in that range. Scans that succeed are
/// paid for by the text they consume; after the first failure, lookups are
/// logarithmic, so unmatched runs cannot make the range quadratic.
#[derive(Default)]
pub(crate) struct BacktickRuns {
	by_length: Option<BTreeMap<usize, Vec<usize>>>,
}

impl BacktickRuns {
	pub(crate) fn reset(&mut self) {
		self.by_length = None;
	}

	fn first_run(
		&mut self,
		src: &[u8],
		range: (usize, usize),
		length: usize,
		from: usize,
		line_end: usize,
	) -> Option<usize> {
		if self.by_length.is_none() {
			let mut cursor = from;

			while let Some(offset) = memchr::memchr(b'`', &src[cursor..line_end]) {
				let start = cursor + offset;
				let run_end = skip_byte(src, start, line_end, b'`');

				if run_end - start == length {
					return Some(start);
				}

				cursor = run_end;
			}

			let mut by_length: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
			let mut cursor = range.0;

			while let Some(offset) = memchr::memchr(b'`', &src[cursor..range.1]) {
				let start = cursor + offset;
				let run_end = skip_byte(src, start, range.1, b'`');

				by_length.entry(run_end - start).or_default().push(start);
				cursor = run_end;
			}

			self.by_length = Some(by_length);

			return None;
		}

		let starts = self.by_length.as_ref()?.get(&length)?;

		starts.get(starts.partition_point(|&start| start < from)).copied().filter(|&start| start < line_end)
	}
}

/// `` `code` ``: a backtick run closed by the next run of the same length on
/// the same line. One space is trimmed from each side when both are present
/// and the content is not only spaces. Returns `(end, content)`.
pub(crate) fn code_span(
	src: &[u8],
	position: usize,
	run_end: usize,
	line_end: usize,
	range: (usize, usize),
	runs: &mut BacktickRuns,
) -> Option<(usize, (usize, usize))> {
	let length = run_end - position;
	let close = runs.first_run(src, range, length, run_end, line_end)?;
	let (mut content_start, mut content_end) = (run_end, close);

	if content_end - content_start >= 2
		&& src[content_start] == b' '
		&& src[content_end - 1] == b' '
		&& src[content_start..content_end].iter().any(|&byte| byte != b' ')
	{
		content_start += 1;
		content_end -= 1;
	}

	Some((close + length, (content_start, content_end)))
}

pub(crate) enum AngleToken {
	User { id: (usize, usize) },
	Role { id: (usize, usize) },
	Channel { id: (usize, usize) },
	Command { name: (usize, usize), id: (usize, usize) },
	CustomEmoji { name: (usize, usize), id: (usize, usize), animated: bool },
	Timestamp { value: (usize, usize), format: u8 },
	Autolink { url: (usize, usize) },
}

fn digits(src: &[u8], from: usize, end: usize, max: usize) -> Option<usize> {
	let digits_end = skip_digits(src, from, end);

	(digits_end > from && digits_end - from <= max).then_some(digits_end)
}

fn closes_at(src: &[u8], at: usize, end: usize) -> Option<usize> {
	(at < end && src[at] == b'>').then_some(at + 1)
}

/// Tokens that start with `<`. Every form is bounded, so a scan never looks
/// further than a few dozen bytes except autolinks, which stop at whitespace.
pub(crate) fn angle_token(src: &[u8], position: usize, line_end: usize) -> Option<(usize, AngleToken)> {
	let end = line_end;
	let at = position + 1;

	if at >= end {
		return None;
	}

	match src[at] {
		b'@' => {
			let (kind_end, role) = match src.get(at + 1) {
				Some(b'&') => (at + 2, true),
				Some(b'!') => (at + 2, false),
				_ => (at + 1, false),
			};
			let id_end = digits(src, kind_end, end, MAX_ID_DIGITS)?;
			let token_end = closes_at(src, id_end, end)?;
			let id = (kind_end, id_end);

			Some((token_end, if role { AngleToken::Role { id } } else { AngleToken::User { id } }))
		}
		b'&' => {
			let id_end = digits(src, at + 1, end, MAX_ID_DIGITS)?;

			Some((closes_at(src, id_end, end)?, AngleToken::Role { id: (at + 1, id_end) }))
		}
		b'#' => {
			let id_end = digits(src, at + 1, end, MAX_ID_DIGITS)?;

			Some((closes_at(src, id_end, end)?, AngleToken::Channel { id: (at + 1, id_end) }))
		}
		b':' | b'a' if src[at] == b':' || src.get(at + 1) == Some(&b':') => {
			let animated = src[at] == b'a';
			let name_start = at + 1 + animated as usize;
			let mut name_end = name_start;

			while name_end < end && is_word_byte(src[name_end]) && name_end - name_start < MAX_EMOJI_NAME {
				name_end += 1;
			}

			if name_end == name_start || name_end >= end || src[name_end] != b':' {
				return None;
			}

			let id_end = digits(src, name_end + 1, end, MAX_ID_DIGITS)?;

			Some((
				closes_at(src, id_end, end)?,
				AngleToken::CustomEmoji { name: (name_start, name_end), id: (name_end + 1, id_end), animated },
			))
		}
		b't' if src.get(at + 1) == Some(&b':') => {
			let value_start = at + 2;
			let sign = (value_start < end && src[value_start] == b'-') as usize;
			let value_end = digits(src, value_start + sign, end, 13)?;
			let magnitude: u64 = core::str::from_utf8(&src[value_start + sign..value_end]).ok()?.parse().ok()?;

			if magnitude > MAX_TIMESTAMP {
				return None;
			}

			let (format, token_end) = if value_end + 2 < end && src[value_end] == b':' {
				let format = src[value_end + 1];

				if !matches!(format, b't' | b'T' | b'd' | b'D' | b'f' | b'F' | b's' | b'S' | b'R') {
					return None;
				}

				(format, closes_at(src, value_end + 2, end)?)
			} else {
				(b'f', closes_at(src, value_end, end)?)
			};

			Some((token_end, AngleToken::Timestamp { value: (value_start, value_end), format }))
		}
		b'/' => {
			let name_start = at + 1;
			let mut cursor = name_start;
			let mut parts = 0;

			loop {
				let part_start = cursor;

				while cursor < end
					&& (is_word_byte(src[cursor]) || src[cursor] == b'-')
					&& cursor - part_start < MAX_COMMAND_PART
				{
					cursor += 1;
				}

				if cursor == part_start {
					return None;
				}

				parts += 1;

				if parts < 3 && cursor < end && src[cursor] == b' ' {
					cursor += 1;
					continue;
				}

				break;
			}

			if cursor >= end || src[cursor] != b':' {
				return None;
			}

			let id_end = digits(src, cursor + 1, end, MAX_ID_DIGITS)?;

			Some((
				closes_at(src, id_end, end)?,
				AngleToken::Command { name: (name_start, cursor), id: (cursor + 1, id_end) },
			))
		}
		_ => {
			let scheme_end = url_scheme(src, at, end)?;
			let mut cursor = scheme_end;

			while cursor < end
				&& cursor - at < MAX_URL_LEN
				&& !matches!(src[cursor], b'>' | b'<' | b'`')
				&& !is_space_at(src, cursor)
			{
				cursor += char_len_at(src, cursor);
			}

			if cursor == scheme_end {
				return None;
			}

			Some((closes_at(src, cursor, end)?, AngleToken::Autolink { url: (at, cursor) }))
		}
	}
}

#[inline]
pub(crate) fn is_space_at(src: &[u8], at: usize) -> bool {
	let byte = src[at];

	if byte < 0x80 {
		return matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r');
	}

	is_whitespace(decode_at(src, at))
}

/// Length of a recognized `scheme://` prefix at `at` (case-insensitive).
pub(crate) fn url_scheme(src: &[u8], at: usize, end: usize) -> Option<usize> {
	const SCHEMES: [&[u8]; 3] = [b"https://", b"http://", b"steam://"];

	SCHEMES.iter().find_map(|scheme| {
		(at + scheme.len() <= end && src[at..at + scheme.len()].eq_ignore_ascii_case(scheme))
			.then_some(at + scheme.len())
	})
}

/// `@everyone` / `@here` standing alone as a word.
pub(crate) fn at_mention(src: &[u8], position: usize, range_start: usize, end: usize) -> Option<(usize, bool)> {
	if position > range_start && is_word_byte(src[position - 1]) {
		return None;
	}

	let rest = &src[position + 1..end];
	let (everyone, len) = if rest.starts_with(b"everyone") {
		(true, 8)
	} else if rest.starts_with(b"here") {
		(false, 4)
	} else {
		return None;
	};
	let token_end = position + 1 + len;

	(token_end == end || !is_word_byte(src[token_end])).then_some((token_end, everyone))
}

/// Bare URL starting at `position`. It must not continue a word, runs to
/// whitespace, `<`, a backtick or a `]` that closes nothing inside it, and
/// gives back trailing punctuation plus any `)` or `]` without a partner.
/// Returns the URL's end.
pub(crate) fn bare_url(src: &[u8], position: usize, range_start: usize, line_end: usize) -> Option<usize> {
	if position > range_start && src[position - 1].is_ascii_alphanumeric() {
		return None;
	}

	let body = url_scheme(src, position, line_end)?;
	let mut end = body;
	let mut open_brackets = 0usize;

	while end < line_end && end - position < MAX_URL_LEN && !matches!(src[end], b'<' | b'`') && !is_space_at(src, end) {
		match src[end] {
			b'[' => open_brackets += 1,
			b']' if open_brackets == 0 => break,
			b']' => open_brackets -= 1,
			_ => {}
		}

		end += char_len_at(src, end);
	}

	let count = |byte: u8| src[position..end].iter().filter(|&&candidate| candidate == byte).count();
	let (open_parens, mut close_parens) = (count(b'('), count(b')'));
	let (open_brackets, mut close_brackets) = (count(b'['), count(b']'));

	loop {
		if end <= body {
			return None;
		}

		let trim = match src[end - 1] {
			b'.' | b',' | b':' | b';' | b'!' | b'?' | b'"' | b'\'' | b'*' | b'_' | b'~' | b'|' => true,
			b')' if close_parens > open_parens => {
				close_parens -= 1;
				true
			}
			b']' if close_brackets > open_brackets => {
				close_brackets -= 1;
				true
			}
			_ => false,
		};

		if !trim {
			return Some(end);
		}

		end -= 1;
	}
}

/// `(destination)` after a link's `]`. Accepts `<url>` or a URL without
/// spaces whose parentheses balance, padded by optional spaces, and only
/// http(s). Returns `(end, url)`.
pub(crate) fn link_destination(src: &[u8], open_paren: usize, line_end: usize) -> Option<(usize, (usize, usize))> {
	if open_paren >= line_end || src[open_paren] != b'(' {
		return None;
	}

	let start = skip_byte(src, open_paren + 1, line_end, b' ');
	let (url, after) = if start < line_end && src[start] == b'<' {
		let mut cursor = start + 1;

		while cursor < line_end && cursor - start < MAX_URL_LEN && !matches!(src[cursor], b'<' | b'>' | b'`') {
			cursor += 1;
		}

		if cursor >= line_end || src[cursor] != b'>' {
			return None;
		}

		((start + 1, cursor), cursor + 1)
	} else {
		let mut cursor = start;
		let mut depth = 0usize;

		while cursor < line_end && cursor - start < MAX_URL_LEN {
			match src[cursor] {
				b'(' => depth += 1,
				b')' if depth == 0 => break,
				b')' => depth -= 1,
				b'`' | b'<' => return None,
				_ if is_space_at(src, cursor) => break,
				_ => {}
			}

			cursor += char_len_at(src, cursor);
		}

		((start, cursor), cursor)
	};
	let mut close = skip_byte(src, after, line_end, b' ');

	if close > after && close < line_end && matches!(src[close], b'"' | b'\'') {
		close = link_title_end(src, close, line_end)?;
	}

	if close >= line_end || src[close] != b')' {
		return None;
	}

	let scheme_end = url_scheme(src, url.0, url.1)?;
	let is_web = src[url.0..scheme_end].eq_ignore_ascii_case(b"http://")
		|| src[url.0..scheme_end].eq_ignore_ascii_case(b"https://");

	(is_web && scheme_end < url.1).then_some((close + 1, url))
}

pub(crate) struct ImageAtom {
	pub end: usize,
	pub alt: (usize, usize),
	pub url: (usize, usize),
}

/// `![alt](source "title")` from the `!`. The alt is plain text up to the first unescaped `]`; the source is any
/// run of non-space characters with balanced parentheses, kept as written; a title is skipped like a link's.
pub(crate) fn image(src: &[u8], bang: usize, line_end: usize) -> Option<ImageAtom> {
	let alt_start = bang + 2;
	let alt_limit = line_end.min(alt_start + MAX_TITLE_LEN);
	let mut cursor = alt_start;

	loop {
		if cursor >= alt_limit {
			return None;
		}

		match src[cursor] {
			b']' => break,
			b'[' => return None,
			b'\\' => cursor += 2,
			_ => cursor += 1,
		}
	}

	let alt = (alt_start, cursor);
	let open_paren = cursor + 1;

	if open_paren >= line_end || src[open_paren] != b'(' {
		return None;
	}

	let url_start = skip_byte(src, open_paren + 1, line_end, b' ');
	let url_limit = line_end.min(url_start + MAX_URL_LEN);
	let mut url_end = url_start;
	let mut depth = 0usize;

	while url_end < url_limit {
		match src[url_end] {
			b'(' => depth += 1,
			b')' if depth == 0 => break,
			b')' => depth -= 1,
			b'`' | b'<' | b'>' => return None,
			_ if is_space_at(src, url_end) => break,
			_ => {}
		}

		url_end += char_len_at(src, url_end);
	}

	if url_end == url_start || depth > 0 {
		return None;
	}

	let mut close = skip_byte(src, url_end, line_end, b' ');

	if close > url_end && close < line_end && matches!(src[close], b'"' | b'\'') {
		close = link_title_end(src, close, line_end)?;
	}

	(close < line_end && src[close] == b')').then_some(ImageAtom { end: close + 1, alt, url: (url_start, url_end) })
}

/// Skips a quoted title after a link destination; titles aren't kept. The
/// title ends at the first matching quote followed by the closing paren, so
/// it may contain that quote. Returns the closing paren's position.
fn link_title_end(src: &[u8], open_quote: usize, line_end: usize) -> Option<usize> {
	let quote = src[open_quote];
	let limit = line_end.min(open_quote + MAX_TITLE_LEN);

	// Spaces are only skipped after a matching quote; skipping them for every byte made a long space run
	// quadratic per unclosed title.
	(open_quote + 1..limit).filter(|&cursor| src[cursor] == quote).find_map(|cursor| {
		let close = skip_byte(src, cursor + 1, line_end, b' ');

		(close < line_end && src[close] == b')').then_some(close)
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	fn url(input: &str) -> Option<&str> {
		bare_url(input.as_bytes(), 0, 0, input.len()).map(|end| &input[..end])
	}

	fn angle(input: &str) -> Option<usize> {
		angle_token(input.as_bytes(), 0, input.len()).map(|(end, _)| end)
	}

	#[test]
	fn bare_urls_give_back_trailing_punctuation() {
		assert_eq!(url("https://x.com."), Some("https://x.com"));
		assert_eq!(url("https://x.com/a_(b))"), Some("https://x.com/a_(b)"));
		assert_eq!(url("https://x.com)"), Some("https://x.com"));
		assert_eq!(url("https://x.com**"), Some("https://x.com"));
		assert_eq!(url("https://evil.com](https://x.com)"), Some("https://evil.com"));
		assert_eq!(url("https://x.com/[a]"), Some("https://x.com/[a]"));
		assert_eq!(url("HTTPS://X.COM/a?b=c"), Some("HTTPS://X.COM/a?b=c"));
		assert_eq!(url("https://."), None);
		assert_eq!(url("ftp://x"), None);
	}

	#[test]
	fn angle_tokens() {
		assert_eq!(angle("<@123>"), Some(6));
		assert_eq!(angle("<@!123>"), Some(7));
		assert_eq!(angle("<@&123>"), Some(7));
		assert_eq!(angle("<&123>"), Some(6));
		assert_eq!(angle("<&>"), None);
		assert_eq!(angle("<#1>"), Some(4));
		assert_eq!(angle("<:wave:9>"), Some(9));
		assert_eq!(angle("<a:wave:9>"), Some(10));
		assert_eq!(angle("<t:1700000000:R>"), Some(16));
		assert_eq!(angle("<t:1700000000>"), Some(14));
		assert_eq!(angle("<t:99999999999999:R>"), None);
		assert_eq!(angle("</ban user:5>"), Some(13));
		assert_eq!(angle("<https://x.com>"), Some(15));
		assert_eq!(angle("<javascript://x>"), None);
		assert_eq!(angle("<@>"), None);
	}

	#[test]
	fn destinations() {
		fn destination(input: &str) -> Option<(usize, &str)> {
			link_destination(input.as_bytes(), 0, input.len())
				.map(|(end, (start, url_end))| (end, &input[start..url_end]))
		}

		assert_eq!(destination("(https://x.com)"), Some((15, "https://x.com")));
		assert_eq!(destination("( https://x.com/(a) )"), Some((21, "https://x.com/(a)")));
		assert_eq!(destination("(<https://x.com/a b>)"), Some((21, "https://x.com/a b")));
		assert_eq!(destination("(javascript:alert(1))"), None);
		assert_eq!(destination("(https://x.com \"title\")"), Some((23, "https://x.com")));
		assert_eq!(destination("(https://)"), None);
	}

	#[test]
	fn images() {
		fn parts(input: &str) -> Option<(usize, &str, &str)> {
			image(input.as_bytes(), 0, input.len())
				.map(|atom| (atom.end, &input[atom.alt.0..atom.alt.1], &input[atom.url.0..atom.url.1]))
		}

		assert_eq!(parts("![a b](attachment://x.png)"), Some((26, "a b", "attachment://x.png")));
		assert_eq!(parts("![](x)"), Some((6, "", "x")));
		assert_eq!(parts("![a\\]b](x)"), Some((10, "a\\]b", "x")));
		assert_eq!(parts("![a]( x \"t\" )"), Some((13, "a", "x")));
		assert_eq!(parts("![a](x_(1))"), Some((11, "a", "x_(1)")));
		assert_eq!(parts("![a]()"), None);
		assert_eq!(parts("![a](x"), None);
		assert_eq!(parts("![a] (x)"), None);
		assert_eq!(parts("![[a]](x)"), None);
		assert_eq!(parts("![a](x y)"), None);
	}
}
