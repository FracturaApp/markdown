//! Character classification. Offsets always sit on char boundaries of valid
//! UTF-8.

use crate::tables::{EMOJI_BASE, EMOJI_MODIFIER, PUNCTUATION};

#[inline(always)]
pub(crate) fn char_len(lead: u8) -> usize {
	if lead < 0x80 {
		1
	} else if lead < 0xE0 {
		2
	} else if lead < 0xF0 {
		3
	} else {
		4
	}
}

#[inline(always)]
pub(crate) fn char_len_at(src: &[u8], index: usize) -> usize {
	char_len(src[index])
}

/// Decodes the scalar value starting at `index`.
#[inline(always)]
pub(crate) fn decode_at(src: &[u8], index: usize) -> u32 {
	let lead = src[index] as u32;

	match char_len(src[index]) {
		1 => lead,
		2 => ((lead & 0x1F) << 6) | (src[index + 1] as u32 & 0x3F),
		3 => ((lead & 0x0F) << 12) | ((src[index + 1] as u32 & 0x3F) << 6) | (src[index + 2] as u32 & 0x3F),
		_ => {
			((lead & 0x07) << 18)
				| ((src[index + 1] as u32 & 0x3F) << 12)
				| ((src[index + 2] as u32 & 0x3F) << 6)
				| (src[index + 3] as u32 & 0x3F)
		}
	}
}

/// Start of the char that ends right before `index`.
#[inline]
pub(crate) fn prev_char_start(src: &[u8], index: usize) -> usize {
	let mut start = index - 1;

	while src[start] & 0xC0 == 0x80 {
		start -= 1;
	}

	start
}

/// `index` moved back to the start of the char it falls inside.
#[inline]
pub(crate) fn char_floor(src: &[u8], mut index: usize) -> usize {
	while index < src.len() && src[index] & 0xC0 == 0x80 {
		index -= 1;
	}

	index
}

/// Unicode whitespace: tab, line feed, form feed, carriage return and the
/// `Zs` category.
#[inline]
pub(crate) fn is_whitespace(scalar: u32) -> bool {
	matches!(scalar, 0x09 | 0x0A | 0x0C | 0x0D | 0x20 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x202F | 0x205F | 0x3000)
}

/// ASCII punctuation, or any char in the Unicode `P` and `S` categories.
#[inline]
pub(crate) fn is_punctuation(scalar: u32) -> bool {
	if scalar < 0x80 {
		return (scalar as u8).is_ascii_punctuation();
	}

	in_ranges(&PUNCTUATION, scalar)
}

/// Spaces and tabs, the only whitespace that indents or pads block syntax.
#[inline(always)]
pub(crate) fn is_blank(byte: u8) -> bool {
	byte == b' ' || byte == b'\t'
}

/// End of the run of spaces and tabs starting at `index`.
#[inline]
pub(crate) fn skip_blanks(src: &[u8], mut index: usize, end: usize) -> usize {
	while index < end && is_blank(src[index]) {
		index += 1;
	}

	index
}

/// End of the run of `byte` starting at `index`.
#[inline]
pub(crate) fn skip_byte(src: &[u8], mut index: usize, end: usize, byte: u8) -> usize {
	while index < end && src[index] == byte {
		index += 1;
	}

	index
}

/// End of the run of ASCII digits starting at `index`.
#[inline]
pub(crate) fn skip_digits(src: &[u8], mut index: usize, end: usize) -> usize {
	while index < end && src[index].is_ascii_digit() {
		index += 1;
	}

	index
}

/// First occurrence of a short needle. Unlike `memmem`, it builds no
/// searcher, which dominates for the 3-byte needles the parser looks for.
#[inline]
pub(crate) fn find_short(haystack: &[u8], needle: &[u8]) -> Option<usize> {
	let mut from = 0;

	while let Some(offset) = memchr::memchr(needle[0], &haystack[from..]) {
		let at = from + offset;

		if haystack[at..].starts_with(needle) {
			return Some(at);
		}

		from = at + 1;
	}

	None
}

/// Number of UTF-16 code units in a UTF-8 slice.
#[inline]
pub(crate) fn utf16_len(bytes: &[u8]) -> usize {
	if bytes.is_ascii() {
		return bytes.len();
	}

	let mut units = 0;

	for &byte in bytes {
		if byte & 0xC0 != 0x80 {
			units += if byte >= 0xF0 { 2 } else { 1 };
		}
	}

	units
}

fn in_ranges(table: &[(u32, u32)], scalar: u32) -> bool {
	table
		.binary_search_by(|&(start, end)| {
			if end < scalar {
				core::cmp::Ordering::Less
			} else if start > scalar {
				core::cmp::Ordering::Greater
			} else {
				core::cmp::Ordering::Equal
			}
		})
		.is_ok()
}

/// `\p{Emoji_Presentation}` or `\p{Extended_Pictographic}`.
#[inline]
pub(crate) fn is_emoji_base(scalar: u32) -> bool {
	scalar >= 0xA9 && in_ranges(&EMOJI_BASE, scalar)
}

#[inline]
pub(crate) fn is_emoji_modifier(scalar: u32) -> bool {
	in_ranges(&EMOJI_MODIFIER, scalar)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn classifies_unicode() {
		assert!(is_whitespace(0x3000));
		assert!(!is_whitespace(0x200B));
		assert!(is_punctuation('!' as u32));
		assert!(is_punctuation('«' as u32));
		assert!(is_punctuation('€' as u32));
		assert!(!is_punctuation('é' as u32));
		assert!(is_emoji_base('😀' as u32));
		assert!(is_emoji_base('©' as u32));
		assert!(!is_emoji_base('#' as u32));
	}

	#[test]
	fn utf16_lengths() {
		assert_eq!(utf16_len(b"abc"), 3);
		assert_eq!(utf16_len("é😀".as_bytes()), 3);
	}
}
