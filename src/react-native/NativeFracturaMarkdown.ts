import { type CodegenTypes, type TurboModule, TurboModuleRegistry } from "react-native";

interface Spec extends TurboModule {
	/** Returns a `JsiParser` (see `react-native.ts`). `rules` is a JSON rule spec, or `""` for the built-in syntax. */
	createParser(rules: string): CodegenTypes.UnsafeObject;
}

export default TurboModuleRegistry.getEnforcing<Spec>("FracturaMarkdown");
