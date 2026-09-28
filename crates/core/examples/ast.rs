//! Prints the JSON AST for the markdown given as the first argument.
//!
//! cargo run --example ast -- '**hi** <@1>'

fn main() {
	let input = std::env::args().nth(1).unwrap_or_default().replace("\\n", "\n");
	let doc = fractura_markdown::parse(&input);

	println!("{}", doc.to_json(&input, None));
}
