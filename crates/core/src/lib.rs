//! Fractura's markdown parser.
//!
//! Parsing runs in two phases. The block phase splits the input into
//! paragraphs, headings (`#`–`###`), subtext (`-#`), quotes (`>`, `>>>`),
//! lists and blank lines; the inline phase parses each block's content for
//! formatting (`**bold**`, `*italic*`, `__underline__`, `~~strike~~`,
//! `||spoiler||`), code, links, mentions, emoji and timestamps. Images
//! (`![alt](url)`) and alerts (`> [!NOTE]`) are opt-in features. Every
//! construct decides what may appear inside it, so `-# ### hi` is subtext
//! containing the text `### hi`.
//!
//! Work is linear in the input: each scan either consumes what it reads or is
//! cached for the rest of its range, and nesting is capped by [`Options`].
//!
//! ```
//! use fractura_markdown::{Options, Parser};
//!
//! let doc = Parser::new().parse("**hi** <@1>", &Options::default());
//!
//! assert_eq!(
//!     doc.to_json("**hi** <@1>", None),
//!     r#"[{"type":"paragraph","value":[{"type":"bold","value":[{"type":"text","value":"hi"}]},{"type":"text","value":" "},{"type":"mention","value":{"type":"user","value":"1"}}]}]"#
//! );
//! ```

mod ast;
mod block;
mod chars;
mod encode;
mod inline;
mod input;
mod json;
mod memo;
mod options;
mod parser;
mod rules;
mod session;
mod tables;

pub use ast::{AlertKind, Children, Document, LinkKind, MentionKind, NodeData, NodeKind, NodeRef};
pub use encode::{BINARY_MAGIC, BinaryOutput, NO_STRING, OffsetUnit};
pub use options::{Features, Options};
pub use parser::{Parser, ParserBuilder};
#[cfg(feature = "regex")]
pub use rules::{BlockPattern, InlinePattern};
pub use rules::{BlockRule, InlineRule, RuleError, RuleMatch};

/// Parses with the built-in syntax and default options.
pub fn parse(input: &str) -> Document {
	Parser::new().parse(input, &Options::default())
}
