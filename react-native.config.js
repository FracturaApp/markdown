/** React Native (and Expo) autolinking for the JSI module in `react-native/`. */
export default {
	dependency: {
		platforms: {
			android: {
				sourceDir: "react-native/android",
				cxxModuleCMakeListsModuleName: "fracturamarkdown",
				cxxModuleCMakeListsPath: "CMakeLists.txt",
				cxxModuleHeaderName: "FracturaMarkdownModule",
			},
		},
	},
};
