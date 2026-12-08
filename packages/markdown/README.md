# @fractura/markdown

The parser behind Fractura's chat markdown, written in Rust and running as WebAssembly or a prebuilt Node addon. It runs in linear time on any input and returns a small typed tree.

```bash
npm install @fractura/markdown
```

```js
import { initMarkdown, parse } from "@fractura/markdown";

await initMarkdown();

parse("**hi** <@1>");
// [{ type: "paragraph", value: [
//   { type: "bold", value: [{ type: "text", value: "hi" }] },
//   { type: "text", value: " " },
//   { type: "mention", value: { type: "user", value: "1" } },
// ] }]
```

| Entry                     |                                                                                                 |
| ------------------------- | ----------------------------------------------------------------------------------------------- |
| `@fractura/markdown`      | The WebAssembly module, for browsers and anything else.                                         |
| `@fractura/markdown/node` | The prebuilt addon for Node, Bun and Electron, falling back to WebAssembly where there is none. |
| `@fractura/markdown/core` | `bindParser` over a parser handle of your own, with the same types and decoding.                |

The dialect, the node types, options, features and custom rules are documented at https://github.com/FracturaApp/markdown
