/**
 * Every published version lives in several files; this keeps them in step.
 *
 *   bun scripts/version.ts                 print every version
 *   bun scripts/version.ts set 0.2.0      write 0.2.0 everywhere and update Cargo.lock and bun.lock
 *   bun scripts/version.ts check v0.2.0   exit 1 unless every version is 0.2.0
 */
import { spawnSync } from "node:child_process";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const root = join(import.meta.dir, "..");
const [command, argument] = process.argv.slice(2);

interface Location {
	file: string;
	label: string;
	pattern: RegExp;
}

/** Each pattern captures the text before the version and the version itself. */
const locations: Location[] = [
	{ file: "Cargo.toml", label: "workspace", pattern: /(\[workspace\.package\]\nversion = ")([^"]+)/ },
	...["fractura-markdown", "fractura-markdown-ffi"].map((crate) => ({
		file: "Cargo.toml",
		label: `${crate} dependency`,
		pattern: new RegExp(`(\\n${crate} = \\{[^}\\n]*version = ")([^"]+)`),
	})),
	{ file: "packages/markdown/package.json", label: "@fractura/markdown", pattern: /(\n\t"version": ")([^"]+)/ },
	{ file: "bindings/python/pyproject.toml", label: "python", pattern: /(\nversion = ")([^"]+)/ },
	...readdirSync(join(root, "packages/markdown/npm")).flatMap((platform) => [
		{ file: `packages/markdown/npm/${platform}/package.json`, label: platform, pattern: /(\n\t"version": ")([^"]+)/ },
		{
			file: "packages/markdown/package.json",
			label: `optional dependency ${platform}`,
			pattern: new RegExp(`(\\n\\t\\t"@fractura/markdown-${platform}": ")([^"]+)`),
		},
	]),
];

const read = (location: Location) => {
	const match = readFileSync(join(root, location.file), "utf8").match(location.pattern);

	if (!match) {
		throw new Error(`No ${location.label} version in ${location.file}`);
	}

	return match[2]!;
};

if (command === "set") {
	if (!argument || !/^\d+\.\d+\.\d+(-[\w.]+)?$/.test(argument)) {
		console.error("Usage: bun scripts/version.ts set <x.y.z>");
		process.exit(1);
	}

	for (const location of locations) {
		const path = join(root, location.file);

		writeFileSync(path, readFileSync(path, "utf8").replace(location.pattern, `$1${argument}`));
	}

	for (const [program, ...args] of [
		["cargo", "update", "--workspace"],
		["bun", "install"],
	]) {
		const result = spawnSync(program!, args, { cwd: root, stdio: "inherit" });

		if (result.status !== 0) {
			process.exit(result.status ?? 1);
		}
	}

	process.exit(0);
}

const expected = command === "check" ? argument?.replace(/^v/, "") : undefined;

if (command === "check" && !expected) {
	console.error("Usage: bun scripts/version.ts check <tag>");
	process.exit(1);
}

let mismatched = false;

for (const location of locations) {
	const version = read(location);
	const wrong = expected !== undefined && version !== expected;

	mismatched ||= wrong;
	console.log(`${wrong ? "MISMATCH " : ""}${version}  ${location.label} (${location.file})`);
}

if (mismatched) {
	console.error(`Not every version is ${expected}`);
	process.exit(1);
}
