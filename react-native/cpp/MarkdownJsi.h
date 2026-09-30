#pragma once

#include <jsi/jsi.h>

#include <string>

namespace fractura::markdown {

/**
 * A parser object for JavaScript, backed by the C ABI: `ruleNames`,
 * `parse(content, features, flags, limits)` returning `{ words, strings }`
 * in the binary format `src/decode.ts` reads, and `dispose()`. `rules` is a
 * JSON rule spec, or empty for the built-in syntax.
 */
facebook::jsi::Object createParser(facebook::jsi::Runtime &runtime, const std::string &rules);

} // namespace fractura::markdown
