//! The grammar, case by case. Each case pins the JSON tree for an input; the
//! JS decoder produces the same shape.

use fractura_markdown::{Features, Options, Parser};

fn json(input: &str) -> String {
	fractura_markdown::parse(input).to_json(input, None)
}

fn json_with(input: &str, options: &Options) -> String {
	Parser::new().parse(input, options).to_json(input, None)
}

fn text(value: &str) -> String {
	format!(r#"{{"type":"text","value":{}}}"#, quote(value))
}

fn quote(value: &str) -> String {
	format!("{value:?}")
}

fn paragraph(children: &[String]) -> String {
	format!(r#"{{"type":"paragraph","value":[{}]}}"#, children.join(","))
}

fn node(kind: &str, children: &[String]) -> String {
	format!(r#"{{"type":"{kind}","value":[{}]}}"#, children.join(","))
}

fn doc(blocks: &[String]) -> String {
	format!("[{}]", blocks.join(","))
}

/// Asserts a single-paragraph input.
fn inline(input: &str, expected: &[String]) {
	assert_eq!(json(input), doc(&[paragraph(expected)]), "input: {input:?}");
}

mod blocks {
	use super::*;

	#[test]
	fn empty_input_has_no_blocks() {
		assert_eq!(json(""), "[]");
	}

	#[test]
	fn paragraphs_keep_single_newlines_and_split_on_blank_lines() {
		assert_eq!(json("a\nb"), doc(&[paragraph(&[text("a\nb")])]));
		assert_eq!(
			json("a\n\n\nb"),
			doc(&[
				paragraph(&[text("a")]),
				r#"{"type":"empty"}"#.into(),
				r#"{"type":"empty"}"#.into(),
				paragraph(&[text("b")])
			])
		);
	}

	#[test]
	fn line_endings_are_normalized() {
		assert_eq!(json("a\r\nb\rc"), doc(&[paragraph(&[text("a\nb\nc")])]));
	}

	#[test]
	fn headings() {
		let heading = |level: u8, children: &[String]| {
			format!(r#"{{"type":"heading","value":{{"level":{level},"content":[{}]}}}}"#, children.join(","))
		};

		assert_eq!(json("# a"), doc(&[heading(1, &[text("a")])]));
		assert_eq!(json("### a **b**  "), doc(&[heading(3, &[text("a "), node("bold", &[text("b")])])]));
		assert_eq!(json("#### a"), doc(&[paragraph(&[text("#### a")])]));
		assert_eq!(json("#a"), doc(&[paragraph(&[text("#a")])]));
		assert_eq!(json("# "), doc(&[paragraph(&[text("# ")])]));
		assert_eq!(json(" # a"), doc(&[paragraph(&[text(" # a")])]));
		assert_eq!(json("text\n# a"), doc(&[paragraph(&[text("text")]), heading(1, &[text("a")])]));
	}

	#[test]
	fn block_syntax_inside_headings_and_subtext_stays_text() {
		assert_eq!(
			json("### -# hi"),
			r####"[{"type":"heading","value":{"level":3,"content":[{"type":"text","value":"-# hi"}]}}]"####
		);
		assert_eq!(json("-# ### hi"), doc(&[node("subtext", &[text("### hi")])]));
		assert_eq!(json("-# > - a"), doc(&[node("subtext", &[text("> - a")])]));
	}

	#[test]
	fn code_blocks_in_headings_stay_inline() {
		assert_eq!(
			json("# ```a```"),
			r#"[{"type":"heading","value":{"level":1,"content":[{"type":"code","value":"a"}]}}]"#
		);
	}

	#[test]
	fn subtext() {
		assert_eq!(
			json("-# small *print*"),
			doc(&[node("subtext", &[text("small "), node("italic", &[text("print")])])])
		);
		assert_eq!(json("-#nope"), doc(&[paragraph(&[text("-#nope")])]));
	}

	#[test]
	fn quotes() {
		assert_eq!(json("> a\n> b"), doc(&[node("blockQuote", &[paragraph(&[text("a\nb")])])]));
		assert_eq!(
			json("> a\n>\n> b"),
			doc(&[node(
				"blockQuote",
				&[paragraph(&[text("a")]), r#"{"type":"empty"}"#.into(), paragraph(&[text("b")])]
			)])
		);
		assert_eq!(json(">a"), doc(&[paragraph(&[text(">a")])]));
		assert_eq!(json("> a\nb"), doc(&[node("blockQuote", &[paragraph(&[text("a")])]), paragraph(&[text("b")])]));
		assert_eq!(json("> > a"), doc(&[node("blockQuote", &[paragraph(&[text("> a")])])]));
		assert_eq!(
			json("> # a\n> -# b"),
			doc(&[node(
				"blockQuote",
				&[
					r#"{"type":"heading","value":{"level":1,"content":[{"type":"text","value":"a"}]}}"#.into(),
					node("subtext", &[text("b")])
				]
			)])
		);
	}

	#[test]
	fn rest_of_message_quotes() {
		assert_eq!(
			json("a\n>>> b\n\nc"),
			doc(&[
				paragraph(&[text("a")]),
				node("blockQuote", &[paragraph(&[text("b")]), r#"{"type":"empty"}"#.into(), paragraph(&[text("c")])])
			])
		);
		assert_eq!(json(">>>\nb"), doc(&[node("blockQuote", &[paragraph(&[text("b")])])]));
		assert_eq!(json(">>>b"), doc(&[paragraph(&[text(">>>b")])]));
	}

	#[test]
	fn lists() {
		assert_eq!(
			json("- a\n- b"),
			r#"[{"type":"list","value":{"ordered":false,"start":null,"items":[[{"type":"paragraph","value":[{"type":"text","value":"a"}]}],[{"type":"paragraph","value":[{"type":"text","value":"b"}]}]]}}]"#
		);
		assert_eq!(
			json("3. a\n7. b"),
			r#"[{"type":"list","value":{"ordered":true,"start":3,"items":[[{"type":"paragraph","value":[{"type":"text","value":"a"}]}],[{"type":"paragraph","value":[{"type":"text","value":"b"}]}]]}}]"#
		);
	}

	#[test]
	fn nested_lists_and_continuations() {
		assert_eq!(
			json("- a\n  - b\n  more\n- c"),
			r#"[{"type":"list","value":{"ordered":false,"start":null,"items":[[{"type":"paragraph","value":[{"type":"text","value":"a"}]},{"type":"list","value":{"ordered":false,"start":null,"items":[[{"type":"paragraph","value":[{"type":"text","value":"b"}]}]]}},{"type":"paragraph","value":[{"type":"text","value":"more"}]}],[{"type":"paragraph","value":[{"type":"text","value":"c"}]}]]}}]"#
		);
	}

	#[test]
	fn lists_end_at_blank_lines_and_unindented_text() {
		assert_eq!(
			json("- a\nb"),
			r#"[{"type":"list","value":{"ordered":false,"start":null,"items":[[{"type":"paragraph","value":[{"type":"text","value":"a"}]}]]}},{"type":"paragraph","value":[{"type":"text","value":"b"}]}]"#
		);
		assert_eq!(json("- a\n\n- b").matches(r#""type":"list""#).count(), 2);
		assert_eq!(json("- a\n1. b").matches(r#""type":"list""#).count(), 2);
	}

	#[test]
	fn list_items_hold_headings_but_not_quotes() {
		assert_eq!(
			json("- # big\n- > no"),
			r#"[{"type":"list","value":{"ordered":false,"start":null,"items":[[{"type":"heading","value":{"level":1,"content":[{"type":"text","value":"big"}]}}],[{"type":"paragraph","value":[{"type":"text","value":"> no"}]}]]}}]"#
		);
	}

	#[test]
	fn list_markers_need_content_and_a_space() {
		assert_eq!(json("-a"), doc(&[paragraph(&[text("-a")])]));
		assert_eq!(json("- "), doc(&[paragraph(&[text("- ")])]));
		assert_eq!(json("1.a"), doc(&[paragraph(&[text("1.a")])]));
		assert_eq!(json("1234567890. a"), doc(&[paragraph(&[text("1234567890. a")])]));
	}

	#[test]
	fn only_lists_starting_at_one_interrupt_paragraphs() {
		assert_eq!(json("in\n2022. was good"), doc(&[paragraph(&[text("in\n2022. was good")])]));
		assert_eq!(json("steps:\n1. a").matches(r#""type":"list""#).count(), 1);
		assert_eq!(json("items:\n- a").matches(r#""type":"list""#).count(), 1);
	}

	#[test]
	fn list_depth_is_capped() {
		let options = Options { max_list_depth: 2, ..Options::default() };
		let nested = json_with("- a\n  - b\n    - c", &options);

		assert_eq!(nested.matches(r#""type":"list""#).count(), 2);
		assert!(nested.contains(r#""value":"b\n- c""#), "{nested}");
	}

	#[test]
	fn code_blocks_keep_their_lines_together() {
		assert_eq!(
			json("```\n# a\n\n- b\n```"),
			r##"[{"type":"paragraph","value":[{"type":"codeBlock","value":{"lang":null,"content":"# a\n\n- b"}}]}]"##
		);
		assert_eq!(
			json("see ```py\nx = 1\n``` after"),
			r#"[{"type":"paragraph","value":[{"type":"text","value":"see "},{"type":"codeBlock","value":{"lang":"py","content":"x = 1"}},{"type":"text","value":" after"}]}]"#
		);
	}

	#[test]
	fn code_blocks_inside_quotes_and_list_items() {
		assert_eq!(
			json("> ```\n> a\n> ```"),
			r#"[{"type":"blockQuote","value":[{"type":"paragraph","value":[{"type":"codeBlock","value":{"lang":null,"content":"a"}}]}]}]"#
		);
		assert_eq!(
			json("- ```\nb\n```\n- c"),
			r#"[{"type":"list","value":{"ordered":false,"start":null,"items":[[{"type":"paragraph","value":[{"type":"codeBlock","value":{"lang":null,"content":"b"}}]}],[{"type":"paragraph","value":[{"type":"text","value":"c"}]}]]}}]"#
		);
	}

	#[test]
	fn escaped_block_syntax_is_text() {
		assert_eq!(json("\\# a"), doc(&[paragraph(&[text("# a")])]));
		assert_eq!(json("\\- a"), doc(&[paragraph(&[text("- a")])]));
		assert_eq!(json("\\> a"), doc(&[paragraph(&[text("> a")])]));
	}

	#[test]
	fn inline_only_mode_ignores_block_syntax() {
		let options = Options { inline_only: true, ..Options::default() };

		assert_eq!(json_with("# a\n\n- b", &options), doc(&[paragraph(&[text("# a\n\n- b")])]));
	}
}

mod emphasis {
	use super::*;

	#[test]
	fn basic_kinds() {
		inline("**b**", &[node("bold", &[text("b")])]);
		inline("*i*", &[node("italic", &[text("i")])]);
		inline("_i_", &[node("italic", &[text("i")])]);
		inline("__u__", &[node("underline", &[text("u")])]);
		inline("~~s~~", &[node("strikethrough", &[text("s")])]);
		inline("||s||", &[node("spoiler", &[text("s")])]);
	}

	#[test]
	fn triple_delimiters_nest() {
		inline("***a***", &[node("italic", &[node("bold", &[text("a")])])]);
		inline("___a___", &[node("italic", &[node("underline", &[text("a")])])]);
		inline("**a *b***", &[node("bold", &[text("a "), node("italic", &[text("b")])])]);
	}

	#[test]
	fn outer_closers_cancel_unclosed_inner_openers() {
		inline("**a *b** c*", &[node("bold", &[text("a *b")]), text(" c*")]);
		inline("**a *b**", &[node("bold", &[text("a *b")])]);
		inline("*a **b* c**", &[node("italic", &[text("a **b")]), text(" c**")]);
		inline("||a **b|| c**", &[node("spoiler", &[text("a **b")]), text(" c**")]);
	}

	#[test]
	fn mixed_widths_still_nest() {
		inline("***a* b**", &[node("bold", &[node("italic", &[text("a")]), text(" b")])]);
		inline("*a **b***", &[node("italic", &[text("a "), node("bold", &[text("b")])])]);
		inline("**a *b* c**", &[node("bold", &[text("a "), node("italic", &[text("b")]), text(" c")])]);
	}

	#[test]
	fn flanking_rules() {
		inline("a * b * c", &[text("a * b * c")]);
		inline("snake_case_name", &[text("snake_case_name")]);
		inline("2*3*4", &[text("2"), node("italic", &[text("3")]), text("4")]);
		inline("_a_b", &[text("_a_b")]);
		inline("(_a_)", &[text("("), node("italic", &[text("a")]), text(")")]);
	}

	#[test]
	fn pair_delimiters_ignore_flanking() {
		inline("|| a ||", &[node("spoiler", &[text(" a ")])]);
		inline("~~ a ~~", &[node("strikethrough", &[text(" a ")])]);
		inline("** a **", &[node("bold", &[text(" a ")])]);
		inline("**  Preserve the check**", &[node("bold", &[text("  Preserve the check")])]);
		inline("**\nValidate searches**", &[node("bold", &[text("\nValidate searches")])]);
		inline("2 ** 3", &[text("2 ** 3")]);
		inline("a | b", &[text("a | b")]);
		inline("~a~", &[text("~a~")]);
		inline("||a||||b||", &[node("spoiler", &[text("a")]), node("spoiler", &[text("b")])]);
	}

	#[test]
	fn formatting_spans_lines_within_a_paragraph_only() {
		inline("**a\nb**", &[node("bold", &[text("a\nb")])]);
		assert_eq!(
			json("**a\n\nb**"),
			doc(&[paragraph(&[text("**a")]), r#"{"type":"empty"}"#.into(), paragraph(&[text("b**")])])
		);
	}

	#[test]
	fn unclosed_delimiters_are_text() {
		inline("**a", &[text("**a")]);
		inline("a__", &[text("a__")]);
		inline("||", &[text("||")]);
	}

	#[test]
	fn disabled_kinds_stay_literal() {
		let options = Options { features: Features::ALL.without(Features::BOLD), ..Options::default() };

		assert_eq!(
			json_with("**a** *b*", &options),
			doc(&[paragraph(&[text("**a** "), node("italic", &[text("b")])])])
		);
	}

	#[test]
	fn deep_nesting_is_flattened() {
		let options = Options { max_inline_depth: 2, ..Options::default() };

		assert_eq!(
			json_with("**a __b ~~c~~ b__ a**", &options),
			doc(&[paragraph(&[node("bold", &[text("a "), node("underline", &[text("b ~~c~~ b")]), text(" a")])])])
		);
	}
}

mod code {
	use super::*;

	fn code(value: &str) -> String {
		format!(r#"{{"type":"code","value":{}}}"#, quote(value))
	}

	#[test]
	fn code_spans() {
		inline("`a`", &[code("a")]);
		inline("``a`b``", &[code("a`b")]);
		inline("`` `a` ``", &[code("`a`")]);
		inline("` a `", &[code("a")]);
		inline("`  `", &[code("  ")]);
		inline("`a", &[text("`a")]);
		inline("``a`", &[text("``a`")]);
	}

	#[test]
	fn code_spans_stay_on_one_line() {
		inline("`a\nb`", &[text("`a\nb`")]);
	}

	#[test]
	fn code_hides_other_syntax() {
		inline("`**a** <@1>`", &[code("**a** <@1>")]);
		inline("**`a**`", &[text("**"), code("a**")]);
	}

	#[test]
	fn code_block_forms() {
		let block = |lang: &str, content: &str| {
			format!(r#"{{"type":"codeBlock","value":{{"lang":{lang},"content":{}}}}}"#, quote(content))
		};

		inline("```a```", &[block("null", "a")]);
		inline("```rust\nfn x() {}\n```", &[block(r#""rust""#, "fn x() {}")]);
		inline("```rust```", &[block("null", "rust")]);
		inline("```c#\nx\n```", &[block(r##""c#""##, "x")]);
		inline("```\n\n\na\n\n```", &[block("null", "a")]);
		inline("``````", &[text("``````")]);
		inline("```a", &[text("```a")]);
	}

	#[test]
	fn escaped_backticks() {
		inline("\\`a`", &[text("`a`")]);
	}
}

mod links {
	use super::*;

	fn url(kind: &str, url: &str) -> String {
		format!(r#"{{"type":"link","value":{{"type":"{kind}","value":{{"url":{}}}}}}}"#, quote(url))
	}

	fn masked(url: &str, content: &[String]) -> String {
		format!(
			r#"{{"type":"link","value":{{"type":"masked","value":{{"url":{},"content":[{}]}}}}}}"#,
			quote(url),
			content.join(",")
		)
	}

	#[test]
	fn bare_urls() {
		inline("see https://x.com/a_b_c.", &[text("see "), url("url", "https://x.com/a_b_c"), text(".")]);
		inline("(https://x.com/wiki/A_(b))", &[text("("), url("url", "https://x.com/wiki/A_(b)"), text(")")]);
		inline("**https://x.com**", &[node("bold", &[url("url", "https://x.com")])]);
		inline("xhttps://x.com", &[text("xhttps://x.com")]);
		inline("steam://run/1", &[url("url", "steam://run/1")]);
		inline("https://x.com", &[url("url", "https://x.com")]);
		inline("see HTTPS://X.COM now", &[text("see "), url("url", "HTTPS://X.COM"), text(" now")]);
	}

	#[test]
	fn autolinks() {
		inline("<https://x.com/a b>", &[text("<"), url("url", "https://x.com/a"), text(" b>")]);
		inline("<https://x.com>", &[url("autolink", "https://x.com")]);
		inline("<ftp://x.com>", &[text("<ftp://x.com>")]);
	}

	#[test]
	fn masked_links() {
		inline("[a *b*](https://x.com)", &[masked("https://x.com", &[text("a "), node("italic", &[text("b")])])]);
		inline("[a](<https://x.com/a b>)", &[masked("https://x.com/a b", &[text("a")])]);
		inline("[a]( https://x.com )", &[masked("https://x.com", &[text("a")])]);
		inline("[[a]](https://x.com)", &[masked("https://x.com", &[text("[a]")])]);
	}

	#[test]
	fn masked_links_drop_titles() {
		inline(r#"[a](https://x.com "hi")"#, &[masked("https://x.com", &[text("a")])]);
		inline("[a](https://x.com 'hi' )", &[masked("https://x.com", &[text("a")])]);
		inline(r#"[a](<https://x.com> "say "hi"")"#, &[masked("https://x.com", &[text("a")])]);
		inline(r#"[a](https://x.com"hi")"#, &[masked(r#"https://x.com"hi""#, &[text("a")])]);
		inline(r#"[a](https://x.com "hi)"#, &[text("[a]("), url("url", "https://x.com"), text(r#" "hi)"#)]);
	}

	#[test]
	fn masked_links_reject_unsafe_or_misleading_targets() {
		inline("[a](javascript:alert(1))", &[text("[a](javascript:alert(1))")]);
		inline("[a](steam://run/1)", &[text("[a]("), url("url", "steam://run/1"), text(")")]);
		inline("[](https://x.com)", &[text("[]("), url("url", "https://x.com"), text(")")]);
		inline(
			"[https://good.com](https://evil.com)",
			&[text("["), url("url", "https://good.com"), text("]("), url("url", "https://evil.com"), text(")")],
		);
		inline(
			"[<@1>](https://x.com)",
			&[text("["), mention("user", "1"), text("]("), url("url", "https://x.com"), text(")")],
		);
	}

	#[test]
	fn formatting_wraps_links() {
		inline(
			"*a [b](https://x.com) c*",
			&[node("italic", &[text("a "), masked("https://x.com", &[text("b")]), text(" c")])],
		);
		inline("**[b](https://x.com)**", &[node("bold", &[masked("https://x.com", &[text("b")])])]);
	}

	#[test]
	fn bare_urls_after_atoms_that_contain_urls() {
		inline(
			"Docs: [guide](https://x.com/docs) or https://y.com 🚀",
			&[
				text("Docs: "),
				masked("https://x.com/docs", &[text("guide")]),
				text(" or "),
				url("url", "https://y.com"),
				text(" "),
				r#"{"type":"emoji","value":{"type":"unicode","value":"🚀"}}"#.into(),
			],
		);
		inline(
			"[a](https://x.com)https://y.com",
			&[masked("https://x.com", &[text("a")]), url("url", "https://y.com")],
		);
		inline(
			"`https://x.com` https://y.com",
			&[r#"{"type":"code","value":"https://x.com"}"#.into(), text(" "), url("url", "https://y.com")],
		);
		inline(
			"<https://x.com> https://y.com",
			&[url("autolink", "https://x.com"), text(" "), url("url", "https://y.com")],
		);
	}

	#[test]
	fn links_do_not_nest_or_span_lines() {
		inline(
			"[a [b](https://x.com)](https://y.com)",
			&[text("[a "), masked("https://x.com", &[text("b")]), text("]("), url("url", "https://y.com"), text(")")],
		);
		inline("[a\nb](https://x.com)", &[text("[a\nb]("), url("url", "https://x.com"), text(")")]);
	}

	fn mention(kind: &str, id: &str) -> String {
		format!(r#"{{"type":"mention","value":{{"type":"{kind}","value":"{id}"}}}}"#)
	}
}

mod tokens {
	use super::*;

	#[test]
	fn mentions() {
		inline(
			"<@1> <@!2> <@&3> <#4>",
			&[
				r#"{"type":"mention","value":{"type":"user","value":"1"}}"#.into(),
				text(" "),
				r#"{"type":"mention","value":{"type":"user","value":"2"}}"#.into(),
				text(" "),
				r#"{"type":"mention","value":{"type":"role","value":"3"}}"#.into(),
				text(" "),
				r#"{"type":"mention","value":{"type":"channel","value":"4"}}"#.into(),
			],
		);
		inline("<@123456789012345678901>", &[text("<@123456789012345678901>")]);
		inline("<&5>", &[r#"{"type":"mention","value":{"type":"role","value":"5"}}"#.into()]);
	}

	#[test]
	fn everyone_and_here_must_stand_alone() {
		inline("@everyone!", &[r#"{"type":"mention","value":{"type":"everyone"}}"#.into(), text("!")]);
		inline("hi @here", &[text("hi "), r#"{"type":"mention","value":{"type":"here"}}"#.into()]);
		inline("mail@here.com", &[text("mail@here.com")]);
		inline("@everyones", &[text("@everyones")]);
	}

	#[test]
	fn command_mentions() {
		inline(
			"</ban user:5>",
			&[r#"{"type":"mention","value":{"type":"command","value":{"name":"ban user","id":"5"}}}"#.into()],
		);
	}

	#[test]
	fn emoji() {
		inline(
			"<:wave:1> <a:dance:2>",
			&[
				r#"{"type":"emoji","value":{"type":"custom","value":{"id":"1","name":"wave","animated":false}}}"#
					.into(),
				text(" "),
				r#"{"type":"emoji","value":{"type":"custom","value":{"id":"2","name":"dance","animated":true}}}"#
					.into(),
			],
		);
		inline(
			"hi 👋🏽!",
			&[text("hi "), r#"{"type":"emoji","value":{"type":"unicode","value":"👋🏽"}}"#.into(), text("!")],
		);
		inline("👨‍👩‍👧", &[r#"{"type":"emoji","value":{"type":"unicode","value":"👨‍👩‍👧"}}"#.into()]);
	}

	#[test]
	fn timestamps() {
		inline("<t:1700000000:R>", &[r#"{"type":"timestamp","value":{"timestamp":1700000000,"format":"R"}}"#.into()]);
		inline("<t:-5>", &[r#"{"type":"timestamp","value":{"timestamp":-5,"format":"f"}}"#.into()]);
		inline("<t:1:X>", &[text("<t:1:X>")]);
		inline("<t:99999999999999>", &[text("<t:99999999999999>")]);
	}

	#[test]
	fn escapes() {
		inline("\\*a\\* \\<@1> \\\\", &[text("*a* <@1> \\")]);
		inline("\\a \\é", &[text("\\a \\é")]);
	}

	#[test]
	fn disabled_tokens_stay_text() {
		let options = Options {
			features: Features::ALL.without(Features::MENTIONS).without(Features::URLS),
			..Options::default()
		};

		assert_eq!(
			json_with("<@1> @here https://x.com", &options),
			doc(&[paragraph(&[text("<@1> @here https://x.com")])])
		);
	}
}

mod custom {
	use super::*;

	fn parser(spec: &str) -> Parser {
		let mut builder = Parser::builder();

		builder.spec(spec).unwrap();
		builder.build()
	}

	#[test]
	fn delimiter_rules() {
		let parser = parser(r#"{"name": "highlight", "kind": "delimiter", "delimiter": "=="}"#);
		let input = "a ==b **c**== ==";

		assert_eq!(
			parser.parse(input, &Options::default()).to_json(input, None),
			r#"[{"type":"paragraph","value":[{"type":"text","value":"a "},{"type":"custom","value":{"rule":"highlight","captures":[],"content":[{"type":"text","value":"b "},{"type":"bold","value":[{"type":"text","value":"c"}]}]}},{"type":"text","value":" =="}]}]"#
		);
	}

	#[test]
	fn inline_regex_rules() {
		let parser = parser(
			r##"[{"name": "ticket", "kind": "inline", "pattern": "#([A-Z]+)-(\\d+)"}, {"name": "tag", "kind": "inline", "pattern": "\\{\\{(.+?)\\}\\}", "content": 1}]"##,
		);
		let input = "fix #CORE-12 and {{*hi*}} #nope";

		assert_eq!(
			parser.parse(input, &Options::default()).to_json(input, None),
			r##"[{"type":"paragraph","value":[{"type":"text","value":"fix "},{"type":"custom","value":{"rule":"ticket","captures":["#CORE-12","CORE","12"]}},{"type":"text","value":" and "},{"type":"custom","value":{"rule":"tag","captures":["{{*hi*}}","*hi*"],"content":[{"type":"italic","value":[{"type":"text","value":"hi"}]}]}},{"type":"text","value":" #nope"}]}]"##
		);
	}

	#[test]
	fn block_regex_rules() {
		let parser = parser(r#"{"name": "callout", "kind": "block", "pattern": "!!! (\\w+) (.+)", "content": 2}"#);
		let input = "!!! warn **careful**\nnext";

		assert_eq!(
			parser.parse(input, &Options::default()).to_json(input, None),
			r#"[{"type":"custom","value":{"rule":"callout","captures":["!!! warn **careful**","warn","**careful**"],"content":[{"type":"bold","value":[{"type":"text","value":"careful"}]}]}},{"type":"paragraph","value":[{"type":"text","value":"next"}]}]"#
		);
	}

	#[test]
	fn rejects_bad_specs() {
		let mut builder = Parser::builder();

		assert!(builder.spec(r#"{"name": "bold", "kind": "delimiter", "delimiter": "=="}"#).is_err());
		assert!(builder.spec(r#"{"name": "x", "kind": "delimiter", "delimiter": "**"}"#).is_err());
		assert!(builder.spec(r#"{"name": "x", "kind": "inline", "pattern": "("}"#).is_err());
		assert!(builder.spec(r#"{"name": "x", "kind": "inline", "pattern": "a", "content": 3}"#).is_err());
		assert!(builder.spec(r#"{"name": "x", "kind": "sparkle"}"#).is_err());
		assert!(builder.spec(r#"{"name": "ok", "kind": "delimiter", "delimiter": "=="}"#).is_ok());
		assert!(builder.spec(r#"{"name": "ok", "kind": "delimiter", "delimiter": "++"}"#).is_err());
	}
}

mod positions {
	use fractura_markdown::{Document, OffsetUnit, Options, Parser};

	fn positioned(input: &str) -> Document {
		Parser::new().parse(input, &Options { positions: true, ..Options::default() })
	}

	#[test]
	fn spans_map_back_to_the_input_in_utf16() {
		let input = "é **b** > x\n> q";
		let json = positioned(input).to_json(input, Some(OffsetUnit::Utf16));

		assert!(json.contains(r#"{"type":"bold","value":[{"type":"text","value":"b","span":{"start":4,"end":5,"innerStart":4,"innerEnd":5}}],"span":{"start":2,"end":7,"innerStart":4,"innerEnd":5}}"#), "{json}");
	}

	#[test]
	fn derived_quote_content_maps_to_original_lines() {
		let input = "> a\n> **b**";
		let json = positioned(input).to_json(input, Some(OffsetUnit::Bytes));

		assert!(json.contains(r#""type":"bold","value":[{"type":"text","value":"b","span":{"start":8,"end":9,"innerStart":8,"innerEnd":9}}],"span":{"start":6,"end":11"#), "{json}");
	}
}

mod tables {
	use super::*;

	fn table(align: &str, header: &[&str], rows: &[&[&str]]) -> String {
		let cells = |cells: &[&str]| {
			let cells: Vec<String> = cells
				.iter()
				.map(|cell| if cell.is_empty() { "[]".into() } else { format!("[{}]", text(cell)) })
				.collect();

			format!("[{}]", cells.join(","))
		};
		let rows: Vec<String> = rows.iter().map(|row| cells(row)).collect();

		format!(
			r#"{{"type":"table","value":{{"align":[{align}],"header":{},"rows":[{}]}}}}"#,
			cells(header),
			rows.join(",")
		)
	}

	#[test]
	fn header_delimiter_and_body_rows() {
		assert_eq!(
			json("| a | b | c | d |\n|:--|:-:|--:|---|\n| 1 | 2 | 3 | 4 |"),
			doc(&[table(r#""left","center","right",null"#, &["a", "b", "c", "d"], &[&["1", "2", "3", "4"]])])
		);
		assert_eq!(json("a | b\n--|--\n1 | 2"), doc(&[table("null,null", &["a", "b"], &[&["1", "2"]])]));
		assert_eq!(json("| a |\n| - |"), doc(&[table("null", &["a"], &[])]));
	}

	#[test]
	fn cells_hold_inline_content_only() {
		assert_eq!(
			json("| **a** | # b |\n|-|-|"),
			r##"[{"type":"table","value":{"align":[null,null],"header":[[{"type":"bold","value":[{"type":"text","value":"a"}]}],[{"type":"text","value":"# b"}]],"rows":[]}}]"##
		);
	}

	#[test]
	fn rows_keep_one_cell_per_column_without_padding() {
		assert_eq!(
			json("a | b\n-|-\n1 | 2 | 3\n| | x"),
			doc(&[table("null,null", &["a", "b"], &[&["1", "2"], &["", "x"]])])
		);
		assert_eq!(json("a | b\n-|-\n| 1 |"), doc(&[table("null,null", &["a", "b"], &[&["1"]])]));
		assert_eq!(json("a | b\n-|-\n| | |"), doc(&[table("null,null", &["a", "b"], &[&["", ""]])]));
	}

	#[test]
	fn escaped_pipes_are_literal_everywhere_in_a_cell() {
		assert_eq!(
			json("| `a\\|b` | \\|\\|s\\|\\| | c \\| d |\n|-|-|-|"),
			r#"[{"type":"table","value":{"align":[null,null,null],"header":[[{"type":"code","value":"a|b"}],[{"type":"spoiler","value":[{"type":"text","value":"s"}]}],[{"type":"text","value":"c | d"}]],"rows":[]}}]"#
		);
		assert_eq!(json("a \\\\| b\n-|-"), doc(&[table("null,null", &["a \\", "b"], &[])]));
	}

	#[test]
	fn delimiter_rows_need_a_pipe_and_matching_cells() {
		for input in ["a | b\n-|", "a | b\n---", "a\n---", "a | b\n-|x", "a | b\n:|:", "a | b\n-:-|-", "a | b\n\n-|-"] {
			assert!(!json(input).contains(r#""type":"table""#), "input: {input:?}");
		}
	}

	#[test]
	fn tables_end_at_blank_lines_block_starts_and_lines_without_pipes() {
		let first = table("null,null", &["a", "b"], &[&["1", "2"]]);

		for rest in ["\nx", "- x|y", "# x|y", "-# x|y", "> x|y", "x\ny|z"] {
			assert_eq!(
				json(&format!("a|b\n-|-\n1|2\n{rest}")),
				format!("[{first},{}", &json(rest)[1..]),
				"rest: {rest:?}"
			);
		}
	}

	#[test]
	fn tables_interrupt_paragraphs() {
		assert_eq!(
			json("intro\na | b\n-|-"),
			doc(&[paragraph(&[text("intro")]), table("null,null", &["a", "b"], &[])])
		);
		assert_eq!(
			json("a | b\nc | d\n-|-"),
			doc(&[paragraph(&[text("a | b")]), table("null,null", &["c", "d"], &[])])
		);
	}

	#[test]
	fn tables_nest_in_quotes_and_list_items() {
		assert!(json("> a | b\n> -|-\n> 1 | 2").starts_with(r#"[{"type":"blockQuote","value":[{"type":"table""#));
		assert!(
			json("- a | b\n  -|-")
				.starts_with(r#"[{"type":"list","value":{"ordered":false,"start":null,"items":[[{"type":"table""#)
		);
	}

	#[test]
	fn tables_can_be_turned_off() {
		let options = Options { features: Features::ALL.without(Features::TABLES), ..Options::default() };

		assert_eq!(json_with("a | b\n-|-", &options), doc(&[paragraph(&[text("a | b\n-|-")])]));
	}
}

mod images {
	use super::*;

	fn on(input: &str) -> String {
		json_with(input, &Options { features: Features::DEFAULT.with(Features::IMAGES), ..Options::default() })
	}

	fn image(url: &str, alt: &str) -> String {
		format!(r#"{{"type":"image","value":{{"url":{},"alt":{}}}}}"#, quote(url), quote(alt))
	}

	#[test]
	fn images_are_off_by_default() {
		assert!(!Features::default().contains(Features::IMAGES));
		inline("![a](attachment://x)", &[text("![a](attachment://x)")]);
		inline("![a](https://x.com/a.png)", &[text("!"), r#"{"type":"link","value":{"type":"masked","value":{"url":"https://x.com/a.png","content":[{"type":"text","value":"a"}]}}}"#.into()]);
	}

	#[test]
	fn images_keep_their_source_as_written() {
		assert_eq!(
			on("![A chart](attachment://chart.png)"),
			doc(&[paragraph(&[image("attachment://chart.png", "A chart")])])
		);
		assert_eq!(on("![](attachment://x)"), doc(&[paragraph(&[image("attachment://x", "")])]));
		assert_eq!(on("![a](https://x.com/a.png)"), doc(&[paragraph(&[image("https://x.com/a.png", "a")])]));
		assert_eq!(on("![a](javascript:alert(1))"), doc(&[paragraph(&[image("javascript:alert(1)", "a")])]));
	}

	#[test]
	fn titles_are_skipped() {
		assert_eq!(on(r#"![a](attachment://x "The title")"#), doc(&[paragraph(&[image("attachment://x", "a")])]));
		assert_eq!(on("![a](attachment://x 'b')"), doc(&[paragraph(&[image("attachment://x", "a")])]));
	}

	#[test]
	fn images_sit_among_text_and_formatting() {
		assert_eq!(
			on("see ![a](attachment://x) and **![b](attachment://y)**!"),
			doc(&[paragraph(&[
				text("see "),
				image("attachment://x", "a"),
				text(" and "),
				node("bold", &[image("attachment://y", "b")]),
				text("!")
			])])
		);
	}

	#[test]
	fn alt_text_is_not_parsed() {
		assert_eq!(on("![**a** <@1>](attachment://x)"), doc(&[paragraph(&[image("attachment://x", "**a** <@1>")])]));
		assert_eq!(on(r"![a\]b](attachment://x)"), doc(&[paragraph(&[image("attachment://x", r"a\]b")])]));
	}

	#[test]
	fn images_inside_links_and_lists() {
		assert_eq!(
			on("[![a](attachment://x)](https://x.com)"),
			format!(
				r#"[{{"type":"paragraph","value":[{{"type":"link","value":{{"type":"masked","value":{{"url":"https://x.com","content":[{}]}}}}}}]}}]"#,
				image("attachment://x", "a")
			)
		);
		assert_eq!(
			on("- ![a](attachment://x)"),
			format!(
				r#"[{{"type":"list","value":{{"ordered":false,"start":null,"items":[[{}]]}}}}]"#,
				paragraph(&[image("attachment://x", "a")])
			)
		);
	}

	#[test]
	fn escaped_or_broken_images_stay_text() {
		assert_eq!(on(r"\![a](attachment://x)"), doc(&[paragraph(&[text("![a](attachment://x)")])]));
		assert_eq!(on("![a](attachment://x"), doc(&[paragraph(&[text("![a](attachment://x")])]));
		assert_eq!(on("![a] (attachment://x)"), doc(&[paragraph(&[text("![a] (attachment://x)")])]));
		assert_eq!(on("![a]()"), doc(&[paragraph(&[text("![a]()")])]));
		assert_eq!(on("![a\nb](attachment://x)"), doc(&[paragraph(&[text("![a\nb](attachment://x)")])]));
		assert_eq!(
			on("`![a](attachment://x)`"),
			doc(&[paragraph(&[r#"{"type":"code","value":"![a](attachment://x)"}"#.into()])])
		);
	}
}

mod alerts {
	use super::*;

	fn on(input: &str) -> String {
		json_with(input, &Options { features: Features::DEFAULT.with(Features::ALERTS), ..Options::default() })
	}

	fn alert(kind: &str, blocks: &[String]) -> String {
		format!(r#"{{"type":"alert","value":{{"kind":"{kind}","content":[{}]}}}}"#, blocks.join(","))
	}

	#[test]
	fn alerts_are_off_by_default() {
		assert!(!Features::default().contains(Features::ALERTS));
		assert_eq!(
			json("> [!DANGER]\n> Careful"),
			doc(&[node("blockQuote", &[paragraph(&[text("[!DANGER]\nCareful")])])])
		);
	}

	#[test]
	fn every_kind() {
		for (marker, kind) in [
			("NOTE", "note"),
			("TIP", "tip"),
			("IMPORTANT", "important"),
			("WARNING", "warning"),
			("CAUTION", "caution"),
			("DANGER", "danger"),
			("warning", "warning"),
		] {
			assert_eq!(
				on(&format!("> [!{marker}]\n> body")),
				doc(&[alert(kind, &[paragraph(&[text("body")])])]),
				"{marker}"
			);
		}
	}

	#[test]
	fn text_may_follow_the_marker() {
		assert_eq!(on("> [!WARNING] Careful here"), doc(&[alert("warning", &[paragraph(&[text("Careful here")])])]));
		assert_eq!(on("> [!TIP]  First\n> second"), doc(&[alert("tip", &[paragraph(&[text("First\nsecond")])])]));
		assert_eq!(on("> [!NOTE]"), doc(&[alert("note", &[])]));
	}

	#[test]
	fn the_body_is_markdown() {
		assert_eq!(
			on("> [!NOTE]\n> **a** [b](https://x.com)\n>\n> - c\n> ```\n> d\n> ```"),
			doc(&[alert(
				"note",
				&[
					paragraph(&[
						node("bold", &[text("a")]),
						text(" "),
						r#"{"type":"link","value":{"type":"masked","value":{"url":"https://x.com","content":[{"type":"text","value":"b"}]}}}"#.into()
					]),
					r#"{"type":"empty"}"#.into(),
					r#"{"type":"list","value":{"ordered":false,"start":null,"items":[[{"type":"paragraph","value":[{"type":"text","value":"c"}]}]]}}"#.into(),
					paragraph(&[r#"{"type":"codeBlock","value":{"lang":null,"content":"d"}}"#.into()])
				]
			)])
		);
	}

	#[test]
	fn anything_else_stays_a_quote() {
		for input in
			["> [!NOPE]\n> a", "> [!NOTE]a", "> [NOTE]\n> a", "> a\n> [!NOTE]", "> [!NOTE ]\n> a", ">>> [!NOTE]\na"]
		{
			assert!(!on(input).contains(r#""type":"alert""#), "{input:?}: {}", on(input));
		}
		assert_eq!(on("[!NOTE] a"), doc(&[paragraph(&[text("[!NOTE] a")])]));
	}
}
