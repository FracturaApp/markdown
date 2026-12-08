// Parses the first argument and prints its tree.
//
//   bun run build                                    # from the repository root
//   node examples/node/parse.mjs '**hi** <@1>'

import { initMarkdown, parse } from "@fractura/markdown/node";

await initMarkdown();

const tree = parse(process.argv[2] ?? "**hi** <@1>", { features: { alerts: true, images: true } });

console.log(JSON.stringify(tree, null, 2));
