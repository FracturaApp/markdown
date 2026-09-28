/**
 * Interactive parser playground.
 *
 *   bun scripts/playground.ts                  serve on http://127.0.0.1:4520 (PORT / HOST to change)
 *   bun scripts/playground.ts --standalone out.html
 *                                              write one self-contained page with the module embedded
 *
 * Uses dist/parser.wasm; build it first with `bun run build:local -- --wasm-only`.
 */
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const root = join(import.meta.dir, "..");
const wasmPath = join(root, "dist/parser.wasm");
const pagePath = join(root, "playground/page.html");

const bundleApp = async () => {
	const result = await Bun.build({
		entrypoints: [join(root, "playground/app.ts")],
		target: "browser",
		format: "iife",
		minify: true,
	});

	if (!result.success) {
		throw new AggregateError(result.logs, "Playground bundle failed");
	}

	return (await result.outputs[0]!.text()).replaceAll("</script", "<\\/script");
};

const renderPage = async (embedWasm: boolean) => {
	const wasm = embedWasm
		? `<script>window.markdownWasmBase64 = "${readFileSync(wasmPath).toString("base64")}";</script>`
		: "";

	return readFileSync(pagePath, "utf8")
		.replace("<!--WASM-->", wasm)
		.replace("/*APP*/", await bundleApp());
};

if (!existsSync(wasmPath)) {
	console.error("dist/parser.wasm is missing: run `bun run build:local -- --wasm-only` first");
	process.exit(1);
}

const standaloneIndex = process.argv.indexOf("--standalone");

if (standaloneIndex !== -1) {
	const output = process.argv[standaloneIndex + 1] ?? join(root, "dist/playground.html");

	writeFileSync(output, await renderPage(true));
	console.log(`wrote ${output}`);
} else {
	const server = Bun.serve({
		hostname: process.env.HOST ?? "127.0.0.1",
		port: Number(process.env.PORT ?? 4520),
		fetch: async (request) => {
			const { pathname } = new URL(request.url);

			if (pathname === "/parser.wasm") {
				return new Response(Bun.file(wasmPath), {
					headers: { "content-type": "application/wasm", "cache-control": "no-store" },
				});
			}

			if (pathname === "/") {
				const page = `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"></head><body>${await renderPage(false)}</body></html>`;

				return new Response(page, {
					headers: { "content-type": "text/html; charset=utf-8", "cache-control": "no-store" },
				});
			}

			return new Response("Not found", { status: 404 });
		},
	});

	console.log(`markdown playground on ${server.url}`);
}
