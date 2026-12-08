//! Node-API addon for `fractura-markdown`. It hands JavaScript the same
//! binary result as the WASM module, so `packages/markdown/src/decode.ts` reads both.

use fractura_markdown_ffi::FmdParser;
use napi::bindgen_prelude::{Error, Result, Status, Uint32Array};
use napi_derive::napi;

#[napi(object)]
pub struct ParseOutput {
	pub words: Uint32Array,
	pub strings: String,
}

#[napi]
pub struct NativeParser {
	/// `None` once disposed.
	inner: Option<FmdParser>,
	rule_names: Vec<String>,
}

fn disposed() -> Error {
	Error::new(Status::InvalidArg, "Markdown parser was disposed")
}

#[napi]
impl NativeParser {
	/// `rules` is a JSON rule spec, or empty for the built-in syntax only.
	#[napi(constructor)]
	pub fn new(rules: String) -> Result<NativeParser> {
		let inner = FmdParser::new(&rules)
			.map_err(|message| Error::new(Status::InvalidArg, format!("Invalid markdown rules: {message}")))?;

		Ok(NativeParser { rule_names: inner.rule_names().to_vec(), inner: Some(inner) })
	}

	#[napi(getter)]
	pub fn rule_names(&self) -> Vec<String> {
		self.rule_names.clone()
	}

	/// `features`, `flags` and `limits` are packed as for `fmd_parse`.
	#[napi]
	pub fn parse(&mut self, content: String, features: u32, flags: u32, limits: u32) -> Result<ParseOutput> {
		let inner = self.inner.as_mut().ok_or_else(disposed)?;

		inner
			.parse(&content, features, flags, limits)
			.map_err(|message| Error::new(Status::GenericFailure, format!("Markdown parse failed: {message}")))?;

		let strings = std::str::from_utf8(inner.strings())
			.map_err(|_| Error::new(Status::GenericFailure, "Markdown parse failed: invalid string table"))?;

		Ok(ParseOutput { words: Uint32Array::new(inner.words().to_vec()), strings: strings.to_owned() })
	}

	#[napi]
	pub fn dispose(&mut self) {
		self.inner = None;
	}
}
