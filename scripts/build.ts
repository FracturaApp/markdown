/**
 * Builds the parser.
 *
 *   bun scripts/build.ts            build in Docker (no local Rust toolchain needed)
 *   bun scripts/build.ts --local    build with the local cargo toolchain
 *   --wasm-only                     skip the native library and Node addon
 *
 * Outputs dist/parser.wasm, dist/native/libfractura_markdown.{so,dylib,dll}
 * and dist/node/fractura_markdown.node.
 */
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";

const root = join(import.meta.dir, "..");
const dist = join(root, "dist");
const args = new Set(process.argv.slice(2));
const wasmOnly = args.has("--wasm-only");

const run = (command: string, commandArgs: string[], env: Record<string, string> = {}) => {
	const result = spawnSync(command, commandArgs, { cwd: root, stdio: "inherit", env: { ...process.env, ...env } });

	if (result.error) {
		throw result.error;
	}

	if (result.status !== 0) {
		process.exit(result.status ?? 1);
	}
};

const hasCommand = (command: string) => spawnSync(command, ["--version"], { stdio: "ignore" }).status === 0;

const buildLocal = () => {
	run("cargo", ["build", "-p", "fractura-markdown-ffi", "--target", "wasm32-unknown-unknown", "--profile", "wasm"], {
		RUSTFLAGS: "-C target-feature=+simd128,+bulk-memory",
	});

	const built = join(root, "target/wasm32-unknown-unknown/wasm/fractura_markdown_ffi.wasm");
	const output = join(dist, "parser.wasm");

	mkdirSync(dist, { recursive: true });

	if (hasCommand("wasm-opt")) {
		// The stripped module has no target_features section, so wasm-opt is given the features rustc enables.
		run("wasm-opt", [
			"-O3",
			"--enable-simd",
			"--enable-bulk-memory",
			"--enable-bulk-memory-opt",
			"--enable-nontrapping-float-to-int",
			"--enable-sign-ext",
			"--enable-mutable-globals",
			"--enable-multivalue",
			"--enable-reference-types",
			"--enable-call-indirect-overlong",
			built,
			"-o",
			output,
		]);
	} else {
		console.warn("wasm-opt not found; copying the unoptimized module");
		copyFileSync(built, output);
	}

	if (wasmOnly) {
		return;
	}

	run("cargo", ["build", "-p", "fractura-markdown-ffi", "-p", "fractura-markdown-node", "--release"]);

	for (const [file, target] of [
		["libfractura_markdown_ffi.so", "native/libfractura_markdown.so"],
		["libfractura_markdown_ffi.dylib", "native/libfractura_markdown.dylib"],
		["fractura_markdown_ffi.dll", "native/fractura_markdown.dll"],
		["libfractura_markdown_node.so", "node/fractura_markdown.node"],
		["libfractura_markdown_node.dylib", "node/fractura_markdown.node"],
		["fractura_markdown_node.dll", "node/fractura_markdown.node"],
	] as const) {
		const source = join(root, "target/release", file);

		if (existsSync(source)) {
			mkdirSync(dirname(join(dist, target)), { recursive: true });
			copyFileSync(source, join(dist, target));
		}
	}
};

const buildDocker = () => {
	run("docker", ["build", "--target", wasmOnly ? "wasm" : "artifacts", "--output", `type=local,dest=${dist}`, "."]);
};

if (args.has("--local")) {
	buildLocal();
} else {
	buildDocker();
}

console.log(`markdown parser built into ${dist}`);
