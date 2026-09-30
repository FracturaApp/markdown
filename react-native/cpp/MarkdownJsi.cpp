#include "MarkdownJsi.h"

#include <fractura_markdown.h>

#include <cstring>
#include <memory>
#include <vector>

namespace fractura::markdown {

namespace jsi = facebook::jsi;

namespace {

std::string lastError() {
  size_t length = 0;
  const uint8_t *message = fmd_last_error(&length);

  return {reinterpret_cast<const char *>(message), length};
}

/** Freed by `dispose()`, or once JavaScript drops the parser's functions. */
struct ParserState {
  FmdParser *parser = nullptr;

  ~ParserState() {
    if (parser) {
      fmd_parser_free(parser);
    }
  }
};

/** A copy of the result's words: the parser overwrites its own on the next parse. */
class WordsBuffer : public jsi::MutableBuffer {
 public:
  WordsBuffer(const uint32_t *words, size_t count) : bytes_(count * sizeof(uint32_t)) {
    if (count > 0) {
      std::memcpy(bytes_.data(), words, bytes_.size());
    }
  }

  size_t size() const override {
    return bytes_.size();
  }

  uint8_t *data() override {
    return bytes_.data();
  }

 private:
  std::vector<uint8_t> bytes_;
};

} // namespace

jsi::Object createParser(jsi::Runtime &runtime, const std::string &rules) {
  auto state = std::make_shared<ParserState>();

  state->parser = fmd_parser_new(reinterpret_cast<const uint8_t *>(rules.data()), rules.size());

  if (!state->parser) {
    throw jsi::JSError(runtime, "Invalid markdown rules: " + lastError());
  }

  size_t ruleCount = fmd_parser_rule_count(state->parser);
  jsi::Array ruleNames(runtime, ruleCount);

  for (size_t index = 0; index < ruleCount; index++) {
    size_t length = 0;
    const uint8_t *name = fmd_parser_rule_name(state->parser, index, &length);

    ruleNames.setValueAtIndex(runtime, index, jsi::String::createFromUtf8(runtime, name, length));
  }

  auto parse = jsi::Function::createFromHostFunction(
      runtime,
      jsi::PropNameID::forAscii(runtime, "parse"),
      4,
      [state](jsi::Runtime &runtime, const jsi::Value &, const jsi::Value *arguments, size_t count) -> jsi::Value {
        if (!state->parser) {
          throw jsi::JSError(runtime, "Markdown parser was disposed");
        }

        if (count < 4) {
          throw jsi::JSError(runtime, "parse(content, features, flags, limits) takes 4 arguments");
        }

        std::string content = arguments[0].asString(runtime).utf8(runtime);
        int32_t status = fmd_parse(
            state->parser,
            reinterpret_cast<const uint8_t *>(content.data()),
            content.size(),
            static_cast<uint32_t>(arguments[1].asNumber()),
            static_cast<uint32_t>(arguments[2].asNumber()),
            static_cast<uint32_t>(arguments[3].asNumber()));

        if (status != FMD_STATUS_OK) {
          throw jsi::JSError(runtime, "Markdown parse failed: " + lastError());
        }

        jsi::Object result(runtime);

        result.setProperty(
            runtime,
            "words",
            jsi::ArrayBuffer(
                runtime,
                std::make_shared<WordsBuffer>(fmd_result_words(state->parser), fmd_result_words_len(state->parser))));
        result.setProperty(
            runtime,
            "strings",
            jsi::String::createFromUtf8(
                runtime, fmd_result_strings(state->parser), fmd_result_strings_len(state->parser)));

        return result;
      });

  auto dispose = jsi::Function::createFromHostFunction(
      runtime,
      jsi::PropNameID::forAscii(runtime, "dispose"),
      0,
      [state](jsi::Runtime &, const jsi::Value &, const jsi::Value *, size_t) -> jsi::Value {
        if (state->parser) {
          fmd_parser_free(state->parser);
          state->parser = nullptr;
        }

        return jsi::Value::undefined();
      });

  jsi::Object parser(runtime);

  parser.setProperty(runtime, "ruleNames", ruleNames);
  parser.setProperty(runtime, "parse", parse);
  parser.setProperty(runtime, "dispose", dispose);

  return parser;
}

} // namespace fractura::markdown
