# fractura-markdown

The parser behind Fractura's chat markdown. It is written in Rust, runs in linear time on any input, and returns a small typed tree that is easy to render in React, native UIs or anything else.

[![CI](https://github.com/FracturaApp/markdown/actions/workflows/ci.yml/badge.svg)](https://github.com/FracturaApp/markdown/actions/workflows/ci.yml)

- **Made for chat.** Mentions, custom emoji, timestamps, spoilers, subtext and quotes that run to the end of the message sit next to the usual bold, italic, code, links, lists and tables.
- **Safe on hostile input.** Work grows linearly with the input, nesting is capped, and links with unsafe or misleading targets stay text.
- **Same tree everywhere.** Rust, WebAssembly, a Node addon, C and Python all produce the same nodes.
- **Configurable.** Switch any syntax off per parse, turn on the opt-in syntax, and add your own delimiters and regex rules.

## Install

```bash
npm install @fractura/markdown
```

```bash
cargo add fractura-markdown
```

## JavaScript

```js
import { initMarkdown, parse } from "@fractura/markdown";

await initMarkdown(); // fetches the parser.wasm that ships with the package

parse("**hi** <@1>");
// [{ type: "paragraph", value: [
//   { type: "bold", value: [{ type: "text", value: "hi" }] },
//   { type: "text", value: " " },
//   { type: "mention", value: { type: "user", value: "1" } },
// ] }]

parse("> [!NOTE]\n> ![chart](attachment://chart.png)", { features: { alerts: true, images: true } });
```

Without an argument, `initMarkdown()` fetches `parser.wasm` from next to the module, which bundlers that understand `new URL(..., import.meta.url)` emit for you. It also takes a URL, a `fetch` response, the module's bytes or a compiled `WebAssembly.Module`, for hosting the file elsewhere (`@fractura/markdown/parser.wasm` is exported for that). Everything is synchronous after it resolves.

In Node, Bun and Electron's main process, import `@fractura/markdown/node` instead. It has the same API and loads the prebuilt native addon for the platform, which npm installs as an optional dependency (`@fractura/markdown-linux-x64-gnu` and so on). Where there is none, such as on musl Linux, glibc older than 2.34, or Windows on arm64, it loads the WebAssembly module from the package instead. Packaged Electron apps can pass the addon's path to `initMarkdown(path)`.

| Function                               | Returns                                                                                                            |
| -------------------------------------- | ------------------------------------------------------------------------------------------------------------------ |
| `initMarkdown(source?)`                | Loads the parser. Safe to call more than once.                                                                     |
| `isMarkdownReady()`                    | Whether `initMarkdown` has finished.                                                                               |
| `parse(content, options?)`             | `BlockNode[]`.                                                                                                     |
| `parseInline(content, options?)`       | `InlineNode[]`: block syntax such as headings, lists and quotes stays text.                                        |
| `parseLazy(content, options?)`         | A `LazyDocument` whose top-level blocks are built only when read, for very long content rendered a part at a time. |
| `createParser(rules?)`                 | A `MarkdownParser` with [custom rules](#custom-rules) and the same three methods, plus `dispose()`.                |
| `getParseStats()`, `resetParseStats()` | How many parses ran, how much text they covered, and timings of the recent ones.                                   |

Options:

| Option           | Default |                                                                                                           |
| ---------------- | ------- | --------------------------------------------------------------------------------------------------------- |
| `features`       |         | Syntax to turn off (`false`) or on (`true`), by [feature name](#features).                                |
| `positions`      | `false` | Adds a `span` to every node: `start`, `end`, `innerStart`, `innerEnd`, in UTF-16 offsets into the string. |
| `maxListDepth`   | `10`    | Deepest list nesting; deeper markers stay text.                                                           |
| `maxInlineDepth` | `32`    | Deepest formatting nesting; deeper formatting is flattened into its parent.                               |

## Rust

```rust
use fractura_markdown::{Features, NodeData, Options, Parser};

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
```

| Item                       |                                                                                                                           |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `parse(input) -> Document` | Parses with the built-in syntax and default options.                                                                      |
| `Parser`                   | `new()`, `builder()` for [custom rules](#custom-rules), `parse(input, options)`, and `parse_into` to reuse a `Document`.  |
| `Document`                 | `children()` iterates the top-level blocks. `to_json(input, positions)` and `encode_binary(...)` serialize it.            |
| `NodeRef`                  | `kind()`, `data()` (a typed `NodeData`), `children()`, `content_range()`, and `source_range()` with `Options::positions`. |
| `Options`                  | `features`, `inline_only`, `max_list_depth`, `max_inline_depth`, `positions`.                                             |
| `Features`                 | One constant per [feature](#features), plus `DEFAULT`, `ALL`, `NONE`, `with()` and `without()`.                           |

The `regex` feature (on by default) adds the regex-backed rules. Turn it off to leave the regex engine out of the binary.

## The dialect

Block syntax, one construct per line:

| Syntax                                                       | Node                                                                  |
| ------------------------------------------------------------ | --------------------------------------------------------------------- |
| Lines of text, split by blank lines                          | `paragraph` (single newlines stay in the text)                        |
| `# `, `## `, `### `                                          | `heading`, levels 1 to 3                                              |
| `-# `                                                        | `subtext`                                                             |
| `> ` on each line                                            | `blockQuote`                                                          |
| `>>> `                                                       | `blockQuote` holding the rest of the message                          |
| `- `, `* `, `1. `                                            | `list`, nested by indentation; an ordered list keeps its first number |
| Pipe rows over a `---` delimiter row, with `:` for alignment | `table`                                                               |
| `> [!NOTE]` and the other alert kinds, opt-in                | `alert`                                                               |
| A blank line between blocks                                  | `empty`                                                               |

Inline syntax:

| Syntax                                                                                 | Node                                                                              |
| -------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| `**bold**`, `*italic*` or `_italic_`, `__underline__`, `~~strike~~`, `\|\|spoiler\|\|` | `bold`, `italic`, `underline`, `strikethrough`, `spoiler`                         |
| `` `code` ``                                                                           | `code`                                                                            |
| ` ``` ` fences, with an optional language on the first line                            | `codeBlock`, which sits inside a paragraph, quote or list item                    |
| `https://…`, `<https://…>`, `[text](https://…)`                                        | `link` of type `url`, `autolink` or `masked`                                      |
| `<@id>`, `<@&id>`, `<#id>`, `</name:id>`, `@everyone`, `@here`                         | `mention` of type `user`, `role`, `channel`, `command`, `everyone` or `here`      |
| `<:name:id>`, `<a:name:id>`, and Unicode emoji                                         | `emoji` of type `custom` or `unicode`                                             |
| `<t:1700000000>`, `<t:1700000000:R>`                                                   | `timestamp`, with the format letter `t`, `T`, `d`, `D`, `f`, `F`, `s`, `S` or `R` |
| `![alt](source)`, opt-in                                                               | `image`                                                                           |
| `\` before a symbol                                                                    | The symbol, as text                                                               |

Every construct decides what may appear inside it, so `-# ### hi` is subtext containing the text `### hi`, and a list item can hold a heading but not a quote. Unclosed or disabled syntax stays as written. [`crates/fractura-markdown/tests/spec.rs`](crates/fractura-markdown/tests/spec.rs) pins the tree for every rule and edge case and is the reference for the dialect.

## Nodes

Every node is `{ type, value }`, plus a `span` when parsed with `positions: true`. The TypeScript types ship with the package.

Inline nodes:

| `type`                                                    | `value`                                                                                                                              |
| --------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| `text`                                                    | `string`                                                                                                                             |
| `bold`, `italic`, `underline`, `strikethrough`, `spoiler` | `InlineNode[]`                                                                                                                       |
| `code`                                                    | `string`                                                                                                                             |
| `codeBlock`                                               | `{ lang: string \| null, content: string }`                                                                                          |
| `link`                                                    | `{ type: "url" \| "autolink", value: { url } }` or `{ type: "masked", value: { url, content: InlineNode[] } }`                       |
| `mention`                                                 | `{ type: "user" \| "role" \| "channel", value: id }`, `{ type: "everyone" \| "here" }` or `{ type: "command", value: { name, id } }` |
| `emoji`                                                   | `{ type: "unicode", value: string }` or `{ type: "custom", value: { id, name, animated } }`                                          |
| `timestamp`                                               | `{ timestamp: number, format }`, with `timestamp` in seconds                                                                         |
| `image`                                                   | `{ url: string, alt: string }`, with the source exactly as written: the renderer decides what it may load                            |
| `custom`                                                  | `{ rule, captures: (string \| null)[], content?: InlineNode[] }`                                                                     |

Block nodes:

| `type`                 | `value`                                                                                                |
| ---------------------- | ------------------------------------------------------------------------------------------------------ |
| `paragraph`, `subtext` | `InlineNode[]`                                                                                         |
| `heading`              | `{ level: 1 \| 2 \| 3, content: InlineNode[] }`                                                        |
| `blockQuote`           | `BlockNode[]`                                                                                          |
| `list`                 | `{ ordered: boolean, start: number \| null, items: BlockNode[][] }`                                    |
| `table`                | `{ align: ("left" \| "center" \| "right" \| null)[], header: InlineNode[][], rows: InlineNode[][][] }` |
| `alert`                | `{ kind: "note" \| "tip" \| "important" \| "warning" \| "caution" \| "danger", content: BlockNode[] }` |
| `empty`                | none: one blank line between blocks                                                                    |
| `custom`               | As above, from a block rule                                                                            |

In Rust the same nodes come from `NodeRef::data()`, where list items, table rows and table cells are child nodes of their own.

## Features

Every piece of syntax is a feature that a parse can turn off; turned off, it stays text. `images` and `alerts` are off unless a parse turns them on.

| Feature                                                    | Default |                                                           |
| ---------------------------------------------------------- | ------- | --------------------------------------------------------- |
| `headings`                                                 | on      | `#` to `###`                                              |
| `subtext`                                                  | on      | `-#`                                                      |
| `lists`                                                    | on      |                                                           |
| `blockQuotes`                                              | on      | `>` and `>>>`                                             |
| `codeBlocks`                                               | on      |                                                           |
| `inlineCode`                                               | on      |                                                           |
| `bold`, `italic`, `underline`, `strikethrough`, `spoilers` | on      |                                                           |
| `maskedLinks`                                              | on      | `[text](url)`                                             |
| `urls`                                                     | on      | Bare URLs and `<url>` autolinks                           |
| `mentions`                                                 | on      | Users, roles, channels, commands, `@everyone` and `@here` |
| `customEmoji`, `unicodeEmoji`                              | on      |                                                           |
| `timestamps`                                               | on      |                                                           |
| `customRules`                                              | on      | The parser's [custom rules](#custom-rules)                |
| `tables`                                                   | on      | Pipe tables                                               |
| `images`                                                   | **off** | `![alt](source)`                                          |
| `alerts`                                                   | **off** | `> [!NOTE]` and friends                                   |

```js
parse(content, { features: { headings: false, tables: false, images: true } });
```

```rust
let features = Features::DEFAULT.without(Features::HEADINGS).with(Features::IMAGES);
```

## Custom rules

A parser can carry extra syntax: delimiters like `==highlight==`, inline regex rules and block regex rules. They produce `custom` nodes.

```js
const parser = createParser([
	{ name: "highlight", kind: "delimiter", delimiter: "==" },
	{ name: "ticket", kind: "inline", pattern: "#([A-Z]+)-(\\d+)" },
	{ name: "callout", kind: "block", pattern: "!!! (\\w+) (.+)", content: 2 },
]);

parser.parse("==hot== #CORE-1");
parser.dispose();
```

Patterns use [`regex-lite`](https://docs.rs/regex-lite) syntax, anchored where the match starts. `content` names the capture group that is parsed as inline markdown. In Rust, `Parser::builder()` takes the same spec as JSON through `spec()`, or rules of your own through `inline_rule()` and `block_rule()`.

## Bindings

|            | Where                                                                                                                                      |                                                                                                                                                                                   |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Rust       | [`fractura-markdown`](crates/fractura-markdown)                                                                                            | The parser.                                                                                                                                                                       |
| C          | [`fractura-markdown-ffi`](crates/fractura-markdown-ffi), [`fractura_markdown.h`](crates/fractura-markdown-ffi/include/fractura_markdown.h) | A C ABI as a `cdylib` and `staticlib`, also built for `wasm32-unknown-unknown`. Results come back as JSON or a compact binary format.                                             |
| JavaScript | [`@fractura/markdown`](packages/markdown)                                                                                                  | The WebAssembly module, with TypeScript types.                                                                                                                                    |
| Node       | [`fractura-markdown-node`](crates/fractura-markdown-node), `@fractura/markdown/node`                                                       | A Node-API addon, prebuilt for Linux x64 and arm64 (glibc), macOS x64 and arm64, and Windows x64.                                                                                 |
| Python     | [`bindings/python`](bindings/python)                                                                                                       | `ctypes` over the C library: `parse(text, features=..., positions=...)` and `Parser(rules)`. Not on PyPI yet.                                                                     |
| Your own   | `@fractura/markdown/core`                                                                                                                  | `bindParser(createHandle)` over a handle you provide, for apps that link the C library themselves (a React Native JSI module, say). Same types and decoding as the default entry. |

```c
FmdParser *parser = fmd_parser_new(NULL, 0);
const char *input = "**hi** <@1>";
uint32_t features = FMD_FEATURES_DEFAULT | FMD_FEATURE_IMAGES;

if (fmd_parse(parser, (const uint8_t *)input, strlen(input), features, FMD_FLAG_JSON, 0) == FMD_STATUS_OK) {
	size_t len = fmd_result_json_len(parser);
	fwrite(fmd_result_json(parser), 1, len, stdout);
}

fmd_parser_free(parser);
```

## Benchmarks

[`bench/run.ts`](bench/run.ts) measures the native parser (through `cargo bench`) and the WebAssembly build over a generated corpus of chat messages, long documents, dense formatting and pathological inputs, and writes the results to `bench/results/latest.md`.

```bash
bun run bench               # the full run
bun run bench --quick       # a shorter one
bun run bench --compare     # fail on a regression against bench/baseline.json
```

CI runs it on request (the `bench` job of the CI workflow, started by hand) and keeps the results as an artifact.

## Examples

- [`examples/node`](examples/node): parse a message with the Node addon.
- [`examples/c`](examples/c): parse a message through the C library (`make`, then `./parse '**hi**'`).
- [`examples/playground`](examples/playground): a page for trying the parser in the browser (`bun run playground`).
- [`crates/fractura-markdown/examples`](crates/fractura-markdown/examples): Rust examples, such as walking the tree (`cargo run --example walk`).

## Development

You need Rust with the `wasm32-unknown-unknown` target and [Bun](https://bun.sh).

```bash
bun install
bun run build        # parser.wasm, the native library and Node addon, then the TypeScript, into packages/markdown/dist
bun run test         # WebAssembly and Node addon tests
bun run test:rust    # Rust tests, including the spec and the robustness tests
bun run lint         # Prettier, TypeScript, rustfmt and Clippy
```

| Path                                                             |                                                                                                                                 |
| ---------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| [`crates/fractura-markdown`](crates/fractura-markdown)           | The parser. `scripts/gen-unicode-tables.ts` regenerates its Unicode tables.                                                     |
| [`crates/fractura-markdown-ffi`](crates/fractura-markdown-ffi)   | The C ABI, its header in `include/`, and a C smoke test in `tests/smoke.c`.                                                     |
| [`crates/fractura-markdown-node`](crates/fractura-markdown-node) | The Node-API addon.                                                                                                             |
| [`packages/markdown`](packages/markdown)                         | `@fractura/markdown`: the TypeScript entries, their tests, the build script, and the platform packages for the addon in `npm/`. |
| [`bindings/python`](bindings/python)                             | The Python binding.                                                                                                             |
| [`bench`](bench)                                                 | The benchmarks.                                                                                                                 |
| [`examples`](examples)                                           | The examples above.                                                                                                             |

A change to the dialect starts in [`crates/fractura-markdown/tests/spec.rs`](crates/fractura-markdown/tests/spec.rs): add the cases, then make them pass. Inputs that once made the parser slow belong in [`crates/fractura-markdown/tests/robustness.rs`](crates/fractura-markdown/tests/robustness.rs). When the binary format or the exported functions change, bump `ABI_VERSION` in `crates/fractura-markdown-ffi` along with the C header, the JavaScript and the Python binding.

### Releasing

1. `bun scripts/version.ts set 0.2.0` writes the version into every crate and package.
2. Commit, then publish a GitHub release tagged `v0.2.0`.
3. The release workflow checks the versions, runs CI, publishes the crates to crates.io, builds the Node addon on each platform, and publishes the platform packages and then `@fractura/markdown` to npm. Anything already published at that version is skipped, so a failed release can be re-run.

## License

MIT
