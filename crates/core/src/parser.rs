//! Public parser API.

use crate::ast::Document;
use crate::json::{self, Value};
use crate::options::Options;
use crate::rules::{BlockRule, InlineRule, RuleError, Rules};

/// A configured parser. Cheap to share: parsing only reads it.
#[derive(Default)]
pub struct Parser {
	rules: Rules,
}

impl Parser {
	/// Parser with the built-in syntax only.
	pub fn new() -> Parser {
		Parser::default()
	}

	pub fn builder() -> ParserBuilder {
		ParserBuilder { rules: Rules::default() }
	}

	pub fn parse(&self, input: &str, options: &Options) -> Document {
		let mut doc = Document::default();

		self.parse_into(input, options, &mut doc);
		doc
	}

	/// Parses into an existing document, reusing its allocations.
	pub fn parse_into(&self, input: &str, options: &Options, doc: &mut Document) {
		crate::session::run(&self.rules, input, options, doc);
	}

	/// Names of the custom rules, in registration order.
	pub fn rule_names(&self) -> &[String] {
		&self.rules.names
	}
}

pub struct ParserBuilder {
	rules: Rules,
}

/// Default window for regex inline rules.
const DEFAULT_MAX_LENGTH: usize = 256;
const MAX_MAX_LENGTH: usize = 8192;

impl ParserBuilder {
	pub fn inline_rule(&mut self, name: &str, rule: impl InlineRule + 'static) -> Result<&mut Self, RuleError> {
		self.rules.add_inline(name, Box::new(rule))?;
		Ok(self)
	}

	pub fn block_rule(&mut self, name: &str, rule: impl BlockRule + 'static) -> Result<&mut Self, RuleError> {
		self.rules.add_block(name, Box::new(rule))?;
		Ok(self)
	}

	/// Wraps inline content between two copies of `delimiter`, e.g. `==`.
	pub fn delimiter(&mut self, name: &str, delimiter: &str) -> Result<&mut Self, RuleError> {
		self.rules.add_delimiter(name, delimiter)?;
		Ok(self)
	}

	/// Adds rules from a JSON spec: one object or an array of them.
	///
	/// ```json
	/// {"name": "highlight", "kind": "delimiter", "delimiter": "=="}
	/// {"name": "ticket", "kind": "inline", "pattern": "#([A-Z]+-\\d+)", "maxLength": 32}
	/// {"name": "callout", "kind": "block", "pattern": "!!! (\\w+) (.+)", "content": 2}
	/// ```
	///
	/// `content` names the capture group parsed as inline markdown and
	/// `caseInsensitive` flips case sensitivity. Inline patterns are tried
	/// where their leading literal appears; patterns that start with anything
	/// else list their possible first chars in `triggers`. Patterns use
	/// `regex-lite` syntax, where `\w`, `\d` and `\s` are ASCII-only.
	pub fn spec(&mut self, spec: &str) -> Result<&mut Self, RuleError> {
		let value = json::parse(spec).map_err(RuleError::InvalidSpec)?;

		match value {
			Value::Array(specs) => {
				for spec in &specs {
					self.add_spec(spec)?;
				}
			}
			spec => self.add_spec(&spec)?,
		}

		Ok(self)
	}

	fn add_spec(&mut self, spec: &Value) -> Result<(), RuleError> {
		let field = |key: &str| spec.get(key);
		let missing = |key: &str| RuleError::InvalidSpec(format!("missing string field `{key}`"));
		let name = field("name").and_then(Value::as_str).ok_or_else(|| missing("name"))?;
		let kind = field("kind").and_then(Value::as_str).ok_or_else(|| missing("kind"))?;

		match kind {
			"delimiter" => {
				let delimiter = field("delimiter").and_then(Value::as_str).ok_or_else(|| missing("delimiter"))?;

				self.rules.add_delimiter(name, delimiter)
			}
			"inline" | "block" => self.add_pattern_spec(name, kind, spec),
			other => Err(RuleError::InvalidSpec(format!("unknown kind `{other}`"))),
		}
	}

	#[cfg(feature = "regex")]
	fn add_pattern_spec(&mut self, name: &str, kind: &str, spec: &Value) -> Result<(), RuleError> {
		use crate::rules::{BlockPattern, InlinePattern};

		let pattern = spec
			.get("pattern")
			.and_then(Value::as_str)
			.ok_or_else(|| RuleError::InvalidSpec("missing string field `pattern`".into()))?;
		let content = match spec.get("content") {
			None | Some(Value::Null) => None,
			Some(value) => {
				Some(value.as_usize().ok_or_else(|| RuleError::InvalidSpec("`content` must be a group index".into()))?)
			}
		};
		let case_insensitive = spec.get("caseInsensitive").and_then(Value::as_bool).unwrap_or(false);

		if kind == "block" {
			return self.rules.add_block(name, Box::new(BlockPattern::new(pattern, content, case_insensitive)?));
		}

		let triggers = match spec.get("triggers") {
			None | Some(Value::Null) => None,
			Some(value) => {
				let triggers = value.as_str().filter(|triggers| !triggers.is_empty() && triggers.is_ascii());

				Some(
					triggers
						.ok_or_else(|| RuleError::InvalidSpec("`triggers` must be a non-empty ASCII string".into()))?
						.bytes()
						.collect(),
				)
			}
		};
		let max_len = match spec.get("maxLength") {
			None | Some(Value::Null) => DEFAULT_MAX_LENGTH,
			Some(value) => value
				.as_usize()
				.filter(|&length| (1..=MAX_MAX_LENGTH).contains(&length))
				.ok_or_else(|| RuleError::InvalidSpec(format!("`maxLength` must be 1..={MAX_MAX_LENGTH}")))?,
		};

		self.rules
			.add_inline(name, Box::new(InlinePattern::new(pattern, content, max_len, case_insensitive, triggers)?))
	}

	#[cfg(not(feature = "regex"))]
	fn add_pattern_spec(&mut self, _name: &str, _kind: &str, _spec: &Value) -> Result<(), RuleError> {
		Err(RuleError::InvalidSpec("regex rules need the `regex` feature".into()))
	}

	pub fn build(self) -> Parser {
		Parser { rules: self.rules }
	}
}
