//! Parse input storage.
//!
//! The store begins with the input, line endings normalized to `\n`. Content
//! that has to be rewritten before it is parsed (quote bodies without their
//! `> ` markers, unindented list items) is appended after it. A segment map
//! remembers where every stored byte came from, so any node resolves back to
//! offsets in the caller's input.

use crate::ast::Span;
use memchr::memchr;

#[derive(Clone, Copy, Debug)]
struct Segment {
	store_start: u32,
	len: u32,
	/// Offset of the first byte's origin: in the raw input for the normalized
	/// input, otherwise in the store.
	origin: u32,
	origin_is_raw: bool,
	/// Bytes that do not exist in the source (inserted newlines, tab
	/// expansion) all resolve to `origin`.
	synthetic: bool,
}

#[derive(Default)]
pub(crate) struct Store {
	bytes: Vec<u8>,
	segments: Vec<Segment>,
	pending_start: usize,
}

impl Store {
	pub(crate) fn load(&mut self, input: &str) {
		let src = input.as_bytes();

		self.bytes.clear();
		self.segments.clear();
		self.bytes.reserve(src.len() + src.len() / 8 + 16);

		let mut copied_until = 0;
		let mut index = 0;

		while let Some(found) = memchr(b'\r', &src[index..]) {
			let carriage_return = index + found;

			self.copy_raw(src, copied_until, carriage_return);
			self.push_synthetic(b"\n", carriage_return as u32, true);
			index = carriage_return + 1 + (src.get(carriage_return + 1) == Some(&b'\n')) as usize;
			copied_until = index;
		}

		self.copy_raw(src, copied_until, src.len());

		if self.segments.is_empty() {
			self.push_segment(0, 0, 0, true, false);
		}
	}

	fn copy_raw(&mut self, src: &[u8], start: usize, end: usize) {
		if start < end {
			let store_start = self.bytes.len();

			self.bytes.extend_from_slice(&src[start..end]);
			self.push_segment(store_start, end - start, start as u32, true, false);
		}
	}

	fn push_segment(&mut self, store_start: usize, len: usize, origin: u32, origin_is_raw: bool, synthetic: bool) {
		self.segments.push(Segment {
			store_start: store_start as u32,
			len: len as u32,
			origin,
			origin_is_raw,
			synthetic,
		});
	}

	fn push_synthetic(&mut self, bytes: &[u8], origin: u32, origin_is_raw: bool) {
		let store_start = self.bytes.len();

		self.bytes.extend_from_slice(bytes);
		self.push_segment(store_start, bytes.len(), origin, origin_is_raw, true);
	}

	#[inline(always)]
	pub(crate) fn bytes(&self) -> &[u8] {
		&self.bytes
	}

	#[inline(always)]
	pub(crate) fn len(&self) -> usize {
		self.bytes.len()
	}

	/// The string a span covers. Spans always sit on char boundaries of
	/// valid UTF-8, so this never needs to re-validate.
	#[inline(always)]
	pub(crate) fn text(&self, span: Span) -> &str {
		let bytes = &self.bytes[span.range()];

		debug_assert!(core::str::from_utf8(bytes).is_ok());
		// SAFETY: the store only ever receives whole chars copied from a `&str`
		// or ASCII literals, and spans are created on char boundaries.
		unsafe { core::str::from_utf8_unchecked(bytes) }
	}

	/// Starts appending a derived buffer.
	pub(crate) fn begin(&mut self) {
		self.pending_start = self.bytes.len();
	}

	/// Appends a copy of `start..end` of the store.
	pub(crate) fn copy(&mut self, start: usize, end: usize) {
		if start < end {
			let store_start = self.bytes.len();

			self.bytes.extend_from_within(start..end);
			self.push_segment(store_start, end - start, start as u32, false, false);
		}
	}

	/// Appends bytes that stand in for the store position `origin`.
	pub(crate) fn synthesize(&mut self, bytes: &[u8], origin: usize) {
		self.push_synthetic(bytes, origin as u32, false);
	}

	/// Finishes the derived buffer started by [`Store::begin`].
	pub(crate) fn finish(&mut self) -> Span {
		Span::new(self.pending_start, self.bytes.len())
	}

	/// Maps a store offset to a byte offset in the raw input, and whether the byte stands in for none there.
	fn resolve_byte(&self, mut offset: u32) -> (u32, bool) {
		let mut synthetic = false;

		loop {
			let index = self.segments.partition_point(|segment| segment.store_start <= offset).saturating_sub(1);
			let segment = self.segments[index];
			let target = if segment.synthetic {
				segment.origin
			} else {
				segment.origin + (offset - segment.store_start).min(segment.len)
			};

			synthetic |= segment.synthetic;

			if segment.origin_is_raw {
				return (target, synthetic);
			}

			offset = target;
		}
	}

	/// Maps a span to a byte range in the raw input. Ends resolve through the
	/// last included byte so a span ending where the next derived buffer
	/// begins stays inside its own buffer; a synthetic last byte ends at the
	/// position it stands in for, which may start a multi-byte char.
	pub(crate) fn resolve_range(&self, span: Span) -> core::ops::Range<usize> {
		let (start, _) = self.resolve_byte(span.start);
		let end = if span.end > span.start {
			let (last, synthetic) = self.resolve_byte(span.end - 1);

			if synthetic { last } else { last + 1 }
		} else {
			start
		};

		start as usize..end.max(start) as usize
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn normalizes_line_endings() {
		let mut store = Store::default();

		store.load("a\r\nb\rc\td");
		assert_eq!(store.bytes(), b"a\nb\nc\td");
	}

	#[test]
	fn resolves_through_normalization_and_derived_buffers() {
		let mut store = Store::default();

		store.load("xy\r\nzz");
		assert_eq!(store.bytes(), b"xy\nzz");
		assert_eq!(store.resolve_range(Span::new(1, 2)), 1..2);
		assert_eq!(store.resolve_range(Span::new(3, 5)), 4..6);

		store.begin();
		store.copy(1, 3);
		store.copy(3, 5);

		let derived = store.finish();

		assert_eq!(store.text(derived), "y\nzz");
		assert_eq!(store.resolve_range(Span::new(derived.start as usize + 2, derived.end as usize)), 4..6);
	}

	#[test]
	fn a_synthetic_byte_before_a_multi_byte_char_ends_on_its_boundary() {
		let mut store = Store::default();

		store.load("a\n é");
		store.begin();
		store.copy(0, 1);
		store.synthesize(b"\n", 3);
		store.copy(3, 5);

		let derived = store.finish();

		assert_eq!(store.text(derived), "a\né");
		assert_eq!(store.resolve_range(Span::new(derived.start as usize + 1, derived.start as usize + 2)), 3..3);
		assert_eq!(store.resolve_range(Span::new(derived.start as usize + 1, derived.end as usize)), 3..5);
	}
}
