/**
 * Builds the parser as static libraries for the React Native module.
 *
 *   bun scripts/build-mobile.ts android   dist/android/<abi>/libfractura_markdown.a
 *   bun scripts/build-mobile.ts ios       dist/ios/FracturaMarkdown.xcframework (needs Xcode)
 *
 * Only the static library is built, so no NDK or Apple linker is involved
 * until the app links it.
 */
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";

const root = join(import.meta.dir, "..");
const dist = join(root, "dist");

const ANDROID_TARGETS = {
	"arm64-v8a": "aarch64-linux-android",
	"armeabi-v7a": "armv7-linux-androideabi",
	x86_64: "x86_64-linux-android",
	x86: "i686-linux-android",
} as const;

const IOS_DEVICE_TARGET = "aarch64-apple-ios";
const IOS_SIMULATOR_TARGETS = ["aarch64-apple-ios-sim", "x86_64-apple-ios"] as const;

const run = (command: string, args: string[]) => {
	const result = spawnSync(command, args, { cwd: root, stdio: "inherit" });

	if (result.error) {
		throw result.error;
	}

	if (result.status !== 0) {
		process.exit(result.status ?? 1);
	}
};

/** Builds the C ABI as a static library for `target`; returns its path. */
const buildStaticLibrary = (target: string) => {
	run("rustup", ["target", "add", target]);
	run("cargo", [
		"rustc",
		"-p",
		"fractura-markdown-ffi",
		"--release",
		"--target",
		target,
		"--crate-type",
		"staticlib",
	]);

	return join(root, "target", target, "release/libfractura_markdown_ffi.a");
};

const buildAndroid = () => {
	for (const [abi, target] of Object.entries(ANDROID_TARGETS)) {
		const library = buildStaticLibrary(target);
		const output = join(dist, "android", abi);

		mkdirSync(output, { recursive: true });
		copyFileSync(library, join(output, "libfractura_markdown.a"));
	}
};

const buildIos = () => {
	if (process.platform !== "darwin") {
		throw new Error("The iOS build needs macOS: xcodebuild packages the xcframework.");
	}

	const staging = join(root, "target/ios-staging");
	const device = join(staging, "device/libfractura_markdown.a");
	const simulator = join(staging, "simulator/libfractura_markdown.a");
	const output = join(dist, "ios/FracturaMarkdown.xcframework");

	rmSync(staging, { recursive: true, force: true });
	rmSync(output, { recursive: true, force: true });
	mkdirSync(join(staging, "device"), { recursive: true });
	mkdirSync(join(staging, "simulator"), { recursive: true });

	copyFileSync(buildStaticLibrary(IOS_DEVICE_TARGET), device);
	run("lipo", ["-create", ...IOS_SIMULATOR_TARGETS.map(buildStaticLibrary), "-output", simulator]);
	run("xcodebuild", ["-create-xcframework", "-library", device, "-library", simulator, "-output", output]);
};

const platform = process.argv[2];

if (platform === "android") {
	buildAndroid();
} else if (platform === "ios") {
	buildIos();
} else {
	throw new Error("Usage: bun scripts/build-mobile.ts <android|ios>");
}
