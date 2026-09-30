#pragma once

#include <FracturaMarkdownSpecJSI.h>

#include <memory>

namespace facebook::react {

class FracturaMarkdownModule : public NativeFracturaMarkdownCxxSpec<FracturaMarkdownModule> {
 public:
  explicit FracturaMarkdownModule(std::shared_ptr<CallInvoker> jsInvoker);

  jsi::Object createParser(jsi::Runtime &runtime, jsi::String rules);
};

} // namespace facebook::react
