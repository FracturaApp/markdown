#include "FracturaMarkdownModule.h"

#include "MarkdownJsi.h"

namespace facebook::react {

FracturaMarkdownModule::FracturaMarkdownModule(std::shared_ptr<CallInvoker> jsInvoker)
    : NativeFracturaMarkdownCxxSpec(std::move(jsInvoker)) {}

jsi::Object FracturaMarkdownModule::createParser(jsi::Runtime &runtime, jsi::String rules) {
  return fractura::markdown::createParser(runtime, rules.utf8(runtime));
}

} // namespace facebook::react
