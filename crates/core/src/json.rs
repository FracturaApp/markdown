//! Minimal JSON reading (rule specs) and string escaping (AST output).

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
	Null,
	Bool(bool),
	Number(f64),
	String(String),
	Array(Vec<Value>),
	Object(Vec<(String, Value)>),
}

impl Value {
	pub(crate) fn get(&self, key: &str) -> Option<&Value> {
		match self {
			Value::Object(entries) => entries.iter().find(|(name, _)| name == key).map(|(_, value)| value),
			_ => None,
		}
	}

	pub(crate) fn as_str(&self) -> Option<&str> {
		match self {
			Value::String(text) => Some(text),
			_ => None,
		}
	}

	pub(crate) fn as_usize(&self) -> Option<usize> {
		match *self {
			Value::Number(number) if number >= 0.0 && number.fract() == 0.0 && number <= u32::MAX as f64 => {
				Some(number as usize)
			}
			_ => None,
		}
	}

	pub(crate) fn as_bool(&self) -> Option<bool> {
		match *self {
			Value::Bool(value) => Some(value),
			_ => None,
		}
	}
}

/// Spec documents are tiny; nesting past this is rejected rather than recursed.
const MAX_DEPTH: usize = 32;

pub(crate) fn parse(text: &str) -> Result<Value, String> {
	let mut reader = Reader { bytes: text.as_bytes(), position: 0 };
	let value = reader.value(0)?;

	reader.whitespace();

	if reader.position != reader.bytes.len() {
		return Err(reader.error("trailing characters"));
	}

	Ok(value)
}

struct Reader<'a> {
	bytes: &'a [u8],
	position: usize,
}

impl Reader<'_> {
	fn error(&self, message: &str) -> String {
		format!("{message} at byte {}", self.position)
	}

	fn whitespace(&mut self) {
		while self.position < self.bytes.len() && matches!(self.bytes[self.position], b' ' | b'\t' | b'\n' | b'\r') {
			self.position += 1;
		}
	}

	fn expect(&mut self, byte: u8) -> Result<(), String> {
		self.whitespace();

		if self.bytes.get(self.position) == Some(&byte) {
			self.position += 1;
			Ok(())
		} else {
			Err(self.error(&format!("expected `{}`", byte as char)))
		}
	}

	fn value(&mut self, depth: usize) -> Result<Value, String> {
		if depth > MAX_DEPTH {
			return Err(self.error("nested too deeply"));
		}

		self.whitespace();

		match self.bytes.get(self.position) {
			Some(b'{') => {
				self.position += 1;

				let mut entries = Vec::new();

				self.whitespace();

				if self.bytes.get(self.position) == Some(&b'}') {
					self.position += 1;
					return Ok(Value::Object(entries));
				}

				loop {
					self.whitespace();

					let key = self.string()?;

					self.expect(b':')?;
					entries.push((key, self.value(depth + 1)?));
					self.whitespace();

					match self.bytes.get(self.position) {
						Some(b',') => self.position += 1,
						Some(b'}') => {
							self.position += 1;
							return Ok(Value::Object(entries));
						}
						_ => return Err(self.error("expected `,` or `}`")),
					}
				}
			}
			Some(b'[') => {
				self.position += 1;

				let mut items = Vec::new();

				self.whitespace();

				if self.bytes.get(self.position) == Some(&b']') {
					self.position += 1;
					return Ok(Value::Array(items));
				}

				loop {
					items.push(self.value(depth + 1)?);
					self.whitespace();

					match self.bytes.get(self.position) {
						Some(b',') => self.position += 1,
						Some(b']') => {
							self.position += 1;
							return Ok(Value::Array(items));
						}
						_ => return Err(self.error("expected `,` or `]`")),
					}
				}
			}
			Some(b'"') => Ok(Value::String(self.string()?)),
			Some(b't') => self.keyword("true", Value::Bool(true)),
			Some(b'f') => self.keyword("false", Value::Bool(false)),
			Some(b'n') => self.keyword("null", Value::Null),
			Some(b'-' | b'0'..=b'9') => {
				let start = self.position;

				while self.position < self.bytes.len()
					&& matches!(self.bytes[self.position], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
				{
					self.position += 1;
				}

				core::str::from_utf8(&self.bytes[start..self.position])
					.ok()
					.and_then(|number| number.parse().ok())
					.map(Value::Number)
					.ok_or_else(|| self.error("invalid number"))
			}
			_ => Err(self.error("expected a value")),
		}
	}

	fn keyword(&mut self, word: &str, value: Value) -> Result<Value, String> {
		if self.bytes[self.position..].starts_with(word.as_bytes()) {
			self.position += word.len();
			Ok(value)
		} else {
			Err(self.error("invalid literal"))
		}
	}

	fn string(&mut self) -> Result<String, String> {
		if self.bytes.get(self.position) != Some(&b'"') {
			return Err(self.error("expected a string"));
		}

		self.position += 1;

		let mut text = String::new();

		loop {
			let Some(&byte) = self.bytes.get(self.position) else {
				return Err(self.error("unterminated string"));
			};

			self.position += 1;

			match byte {
				b'"' => return Ok(text),
				b'\\' => {
					let escaped = *self.bytes.get(self.position).ok_or_else(|| self.error("unterminated escape"))?;

					self.position += 1;

					match escaped {
						b'"' | b'\\' | b'/' => text.push(escaped as char),
						b'b' => text.push('\u{8}'),
						b'f' => text.push('\u{c}'),
						b'n' => text.push('\n'),
						b'r' => text.push('\r'),
						b't' => text.push('\t'),
						b'u' => {
							let high = self.hex4()?;
							let scalar = if (0xD800..0xDC00).contains(&high) {
								if self.bytes[self.position..].starts_with(b"\\u") {
									self.position += 2;

									let low = self.hex4()?;

									0x10000 + ((high - 0xD800) << 10) + (low.wrapping_sub(0xDC00) & 0x3FF)
								} else {
									0xFFFD
								}
							} else {
								high
							};

							text.push(char::from_u32(scalar).unwrap_or('\u{FFFD}'));
						}
						_ => return Err(self.error("invalid escape")),
					}
				}
				_ => {
					let start = self.position - 1;
					let mut end = self.position;

					while end < self.bytes.len() && !matches!(self.bytes[end], b'"' | b'\\') {
						end += 1;
					}

					text.push_str(
						core::str::from_utf8(&self.bytes[start..end]).map_err(|_| self.error("invalid UTF-8"))?,
					);
					self.position = end;
				}
			}
		}
	}

	fn hex4(&mut self) -> Result<u32, String> {
		let digits =
			self.bytes.get(self.position..self.position + 4).ok_or_else(|| self.error("short unicode escape"))?;
		let value = core::str::from_utf8(digits)
			.ok()
			.and_then(|digits| u32::from_str_radix(digits, 16).ok())
			.ok_or_else(|| self.error("invalid unicode escape"))?;

		self.position += 4;
		Ok(value)
	}
}

/// Appends `text` as a JSON string literal.
pub(crate) fn write_string(out: &mut String, text: &str) {
	out.push('"');

	let mut plain_from = 0;

	for (index, byte) in text.bytes().enumerate() {
		let escape = match byte {
			b'"' => "\\\"",
			b'\\' => "\\\\",
			b'\n' => "\\n",
			b'\r' => "\\r",
			b'\t' => "\\t",
			0x00..=0x1F => "",
			_ => continue,
		};

		out.push_str(&text[plain_from..index]);

		if escape.is_empty() {
			out.push_str(&format!("\\u{byte:04x}"));
		} else {
			out.push_str(escape);
		}

		plain_from = index + 1;
	}

	out.push_str(&text[plain_from..]);
	out.push('"');
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn reads_specs() {
		let value = parse(r#"{"name": "xé", "content": 1, "list": [true, null, -2.5], "emoji": "😀"}"#).unwrap();

		assert_eq!(value.get("name").and_then(Value::as_str), Some("xé"));
		assert_eq!(value.get("content").and_then(Value::as_usize), Some(1));
		assert_eq!(value.get("emoji").and_then(Value::as_str), Some("😀"));
		assert!(parse("{").is_err());
		assert!(parse("[1,]").is_err());
	}

	#[test]
	fn escapes_strings() {
		let mut out = String::new();

		write_string(&mut out, "a\"b\\c\nd\u{1}é");
		assert_eq!(out, r#""a\"b\\c\nd\u0001é""#);
	}
}
