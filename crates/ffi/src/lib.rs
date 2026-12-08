//! C ABI for `fractura-markdown`, shared by the native library and the WASM
//! module. See `include/fractura_markdown.h` for the contract. [`FmdParser`]
//! is the same interface for Rust hosts such as the Node addon.
//!
//! A parser handle owns its output buffers: each parse overwrites them, and
//! the pointers returned by the `fmd_result_*` functions stay valid until the
//! next parse or `fmd_parser_free`.

use fractura_markdown::{BinaryOutput, Document, Features, OffsetUnit, Options, Parser};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Bumped whenever the exported functions or the binary format change.
pub const ABI_VERSION: u32 = 3;

pub const FLAG_INLINE_ONLY: u32 = 1 << 0;
pub const FLAG_POSITIONS: u32 = 1 << 1;
pub const FLAG_JSON: u32 = 1 << 2;
const UNIT_SHIFT: u32 = 3;

pub const STATUS_OK: i32 = 0;
pub const STATUS_INVALID_UTF8: i32 = 1;
pub const STATUS_INVALID_RULES: i32 = 2;
pub const STATUS_PANIC: i32 = 3;
pub const STATUS_NULL: i32 = 4;

pub struct FmdParser {
	parser: Parser,
	document: Document,
	binary: BinaryOutput,
	json: String,
}

impl FmdParser {
	/// `spec` is a JSON rule spec (an object or array), or empty for the
	/// built-in syntax only.
	pub fn new(spec: &str) -> Result<FmdParser, String> {
		let parser = if spec.is_empty() {
			Parser::new()
		} else {
			let mut builder = Parser::builder();

			builder.spec(spec).map_err(|error| error.to_string())?;
			builder.build()
		};

		Ok(FmdParser { parser, document: Document::default(), binary: BinaryOutput::default(), json: String::new() })
	}

	/// Custom rule names, which the binary format references by index.
	pub fn rule_names(&self) -> &[String] {
		self.parser.rule_names()
	}

	/// Parses `text` into this handle's output buffers. `features`, `flags`
	/// and `limits` are packed as described on [`fmd_parse`].
	pub fn parse(&mut self, text: &str, features: u32, flags: u32, limits: u32) -> Result<(), &'static str> {
		let defaults = Options::default();
		let list_depth = (limits & 0xFF) as u8;
		let inline_depth = ((limits >> 8) & 0xFFFF) as u16;
		let options = Options {
			features: Features::from_bits(features),
			inline_only: flags & FLAG_INLINE_ONLY != 0,
			max_list_depth: if list_depth == 0 { defaults.max_list_depth } else { list_depth },
			max_inline_depth: if inline_depth == 0 { defaults.max_inline_depth } else { inline_depth },
			positions: flags & FLAG_POSITIONS != 0,
		};
		let unit = match (flags >> UNIT_SHIFT) & 0b11 {
			1 => OffsetUnit::Utf16,
			2 => OffsetUnit::Chars,
			_ => OffsetUnit::Bytes,
		};
		let outcome = catch_unwind(AssertUnwindSafe(|| {
			self.parser.parse_into(text, &options, &mut self.document);

			if flags & FLAG_JSON != 0 {
				self.json = self.document.to_json(text, options.positions.then_some(unit));
			} else {
				self.document.encode_binary(text, unit, options.positions, &mut self.binary);
			}
		}));

		outcome.map_err(|_| {
			self.document = Document::default();
			"panic while parsing"
		})
	}

	/// The binary result's word stream.
	pub fn words(&self) -> &[u32] {
		&self.binary.words
	}

	/// The binary result's string table (UTF-8).
	pub fn strings(&self) -> &[u8] {
		&self.binary.strings
	}

	/// The result of a parse with [`FLAG_JSON`].
	pub fn json(&self) -> &str {
		&self.json
	}
}

thread_local! {
	static LAST_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

fn set_error(message: impl Into<String>) {
	LAST_ERROR.with(|error| *error.borrow_mut() = message.into());
}

/// # Safety
/// `ptr` must be valid for `len` bytes (or `len` must be 0).
unsafe fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
	if len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(ptr, len) } }
}

#[unsafe(no_mangle)]
pub extern "C" fn fmd_abi_version() -> u32 {
	ABI_VERSION
}

/// Allocates `len` bytes for the caller to fill (the WASM host uses this to
/// pass input). Returns null when `len` is 0.
#[unsafe(no_mangle)]
pub extern "C" fn fmd_alloc(len: usize) -> *mut u8 {
	if len == 0 {
		return std::ptr::null_mut();
	}

	let mut buffer = std::mem::ManuallyDrop::new(Vec::<u8>::with_capacity(len));

	buffer.as_mut_ptr()
}

/// Frees memory from [`fmd_alloc`] with the same `len`.
///
/// # Safety
/// `ptr` must come from `fmd_alloc(len)` and not be freed twice.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_free(ptr: *mut u8, len: usize) {
	if !ptr.is_null() && len != 0 {
		drop(unsafe { Vec::from_raw_parts(ptr, 0, len) });
	}
}

/// Creates a parser. `rules` is a JSON rule spec (an object or array) or
/// empty for the built-in syntax only. Returns null on invalid rules; see
/// [`fmd_last_error`].
///
/// # Safety
/// `rules` must be valid for `rules_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_parser_new(rules: *const u8, rules_len: usize) -> *mut FmdParser {
	let spec = unsafe { bytes(rules, rules_len) };
	let built = catch_unwind(|| {
		let spec = std::str::from_utf8(spec).map_err(|_| "rules are not valid UTF-8".to_owned())?;

		FmdParser::new(spec)
	});

	match built {
		Ok(Ok(parser)) => Box::into_raw(Box::new(parser)),
		Ok(Err(message)) => {
			set_error(message);
			std::ptr::null_mut()
		}
		Err(_) => {
			set_error("panic while building the parser");
			std::ptr::null_mut()
		}
	}
}

/// # Safety
/// `parser` must come from [`fmd_parser_new`] and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_parser_free(parser: *mut FmdParser) {
	if !parser.is_null() {
		drop(unsafe { Box::from_raw(parser) });
	}
}

/// Parses `input` (UTF-8). `features` is a bit set in `Features` order,
/// `flags` combines `FLAG_*` with the offset unit (`0` bytes, `1` UTF-16,
/// `2` chars) shifted by 3, and `limits` packs the max list depth (bits
/// 0–7) and max inline depth (bits 8–23); 0 keeps a default.
///
/// # Safety
/// `parser` must be a live handle and `input` valid for `input_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_parse(
	parser: *mut FmdParser,
	input: *const u8,
	input_len: usize,
	features: u32,
	flags: u32,
	limits: u32,
) -> i32 {
	let Some(handle) = (unsafe { parser.as_mut() }) else {
		set_error("null parser");
		return STATUS_NULL;
	};
	let Ok(text) = std::str::from_utf8(unsafe { bytes(input, input_len) }) else {
		set_error("input is not valid UTF-8");
		return STATUS_INVALID_UTF8;
	};
	match handle.parse(text, features, flags, limits) {
		Ok(()) => STATUS_OK,
		Err(message) => {
			set_error(message);
			STATUS_PANIC
		}
	}
}

/// # Safety
/// `parser` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_result_words(parser: *const FmdParser) -> *const u32 {
	unsafe { parser.as_ref() }.map_or(std::ptr::null(), |handle| handle.words().as_ptr())
}

/// # Safety
/// `parser` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_result_words_len(parser: *const FmdParser) -> usize {
	unsafe { parser.as_ref() }.map_or(0, |handle| handle.words().len())
}

/// # Safety
/// `parser` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_result_strings(parser: *const FmdParser) -> *const u8 {
	unsafe { parser.as_ref() }.map_or(std::ptr::null(), |handle| handle.strings().as_ptr())
}

/// # Safety
/// `parser` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_result_strings_len(parser: *const FmdParser) -> usize {
	unsafe { parser.as_ref() }.map_or(0, |handle| handle.strings().len())
}

/// # Safety
/// `parser` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_result_json(parser: *const FmdParser) -> *const u8 {
	unsafe { parser.as_ref() }.map_or(std::ptr::null(), |handle| handle.json().as_ptr())
}

/// # Safety
/// `parser` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_result_json_len(parser: *const FmdParser) -> usize {
	unsafe { parser.as_ref() }.map_or(0, |handle| handle.json().len())
}

/// Number of custom rules, which the binary format references by index.
///
/// # Safety
/// `parser` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_parser_rule_count(parser: *const FmdParser) -> usize {
	unsafe { parser.as_ref() }.map_or(0, |handle| handle.rule_names().len())
}

/// Name of custom rule `index` (UTF-8, not NUL-terminated); length in `len`.
///
/// # Safety
/// `parser` must be a live handle and `len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_parser_rule_name(parser: *const FmdParser, index: usize, len: *mut usize) -> *const u8 {
	let name = unsafe { parser.as_ref() }.and_then(|handle| handle.rule_names().get(index));

	if let Some(len) = unsafe { len.as_mut() } {
		*len = name.map_or(0, |name| name.len());
	}

	name.map_or(std::ptr::null(), |name| name.as_ptr())
}

/// Message for the last failure on this thread (UTF-8, not NUL-terminated).
///
/// # Safety
/// `len` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_last_error(len: *mut usize) -> *const u8 {
	LAST_ERROR.with(|error| {
		let error = error.borrow();

		if let Some(len) = unsafe { len.as_mut() } {
			*len = error.len();
		}

		error.as_ptr()
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn parses_through_the_c_abi() {
		let parser = unsafe { fmd_parser_new(std::ptr::null(), 0) };
		let input = "**hi** <@1>";

		assert!(!parser.is_null());

		let status = unsafe { fmd_parse(parser, input.as_ptr(), input.len(), Features::ALL.bits(), FLAG_JSON, 0) };

		assert_eq!(status, STATUS_OK);

		let json = unsafe { std::slice::from_raw_parts(fmd_result_json(parser), fmd_result_json_len(parser)) };

		assert!(std::str::from_utf8(json).unwrap().starts_with(r#"[{"type":"paragraph""#));

		let status =
			unsafe { fmd_parse(parser, input.as_ptr(), input.len(), Features::ALL.bits(), 1 << UNIT_SHIFT, 0) };

		assert_eq!(status, STATUS_OK);
		assert_eq!(unsafe { *fmd_result_words(parser) }, fractura_markdown::BINARY_MAGIC);

		unsafe { fmd_parser_free(parser) };
	}

	#[test]
	fn reports_invalid_rules_and_input() {
		let spec = r#"{"name": "bold", "kind": "delimiter", "delimiter": "=="}"#;
		let parser = unsafe { fmd_parser_new(spec.as_ptr(), spec.len()) };
		let mut len = 0;

		assert!(parser.is_null());

		let message = unsafe { std::slice::from_raw_parts(fmd_last_error(&mut len), len) };

		assert!(std::str::from_utf8(message).unwrap().contains("bold"));

		let parser = unsafe { fmd_parser_new(std::ptr::null(), 0) };
		let invalid = [0xFFu8, 0xFE];

		assert_eq!(unsafe { fmd_parse(parser, invalid.as_ptr(), invalid.len(), 0, 0, 0) }, STATUS_INVALID_UTF8);
		unsafe { fmd_parser_free(parser) };
	}
}
