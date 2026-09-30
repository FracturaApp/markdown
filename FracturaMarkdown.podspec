require "json"

package = JSON.parse(File.read(File.join(__dir__, "package.json")))

# The JSI module in react-native/cpp over the Rust parser, which
# `bun run --cwd packages/markdown build:ios` builds into dist/ios.
Pod::Spec.new do |s|
  s.name         = "FracturaMarkdown"
  s.version      = package["version"]
  s.summary      = "Fractura's markdown parser for React Native"
  s.homepage     = "https://fractura.org"
  s.license      = "UNLICENSED"
  s.authors      = "Fractura"
  s.platforms    = { :ios => min_ios_version_supported }
  s.source       = { :git => "https://github.com/FracturaApp/fractura.git" }

  s.source_files = "react-native/cpp/**/*.{h,cpp}", "react-native/ios/**/*.{h,mm}", "include/fractura_markdown.h"
  s.vendored_frameworks = "dist/ios/FracturaMarkdown.xcframework"
  s.pod_target_xcconfig = { "HEADER_SEARCH_PATHS" => "\"$(PODS_TARGET_SRCROOT)/include\"" }

  install_modules_dependencies(s)
end
