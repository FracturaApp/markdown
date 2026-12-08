//! Walks the top-level blocks of a message with an alert, then prints the tree as JSON.
//!
//! cargo run --example walk

use fractura_markdown::{Features, NodeData, Options, Parser};

fn main() {
	let input = "**hi** <@1>\n> [!TIP]\n> Read this";
	let options = Options { features: Features::DEFAULT.with(Features::ALERTS), ..Options::default() };
	let doc = Parser::new().parse(input, &options);

	for block in doc.children() {
		match block.data() {
			NodeData::Paragraph => println!("paragraph with {} children", block.children().count()),
			NodeData::Alert { kind } => println!("{} alert", kind.name()),
			other => println!("{other:?}"),
		}
	}

	// The same tree as the JavaScript API returns, as JSON.
	println!("{}", doc.to_json(input, None));
}
