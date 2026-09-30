# Linked into the app's `appmodules` by React Native autolinking (see
# react-native.config.js). The parser itself is the Rust static library that
# `bun run --cwd packages/markdown build:android` puts in dist/android.
cmake_minimum_required(VERSION 3.13)
project(fracturamarkdown)

set(MARKDOWN_ROOT ${CMAKE_CURRENT_SOURCE_DIR}/../..)
set(MARKDOWN_LIBRARY ${MARKDOWN_ROOT}/dist/android/${ANDROID_ABI}/libfractura_markdown.a)

if(NOT EXISTS ${MARKDOWN_LIBRARY})
  message(FATAL_ERROR "${MARKDOWN_LIBRARY} is missing; run `bun run --cwd packages/markdown build:android`.")
endif()

add_library(fractura_markdown_ffi STATIC IMPORTED)
set_target_properties(fractura_markdown_ffi PROPERTIES IMPORTED_LOCATION ${MARKDOWN_LIBRARY})

add_library(fracturamarkdown STATIC
  ${MARKDOWN_ROOT}/react-native/cpp/FracturaMarkdownModule.cpp
  ${MARKDOWN_ROOT}/react-native/cpp/MarkdownJsi.cpp
)

target_include_directories(fracturamarkdown PUBLIC ${MARKDOWN_ROOT}/react-native/cpp ${MARKDOWN_ROOT}/include)
target_link_libraries(fracturamarkdown jsi reactnative react_codegen_FracturaMarkdownSpec fractura_markdown_ffi log)
target_compile_reactnative_options(fracturamarkdown PRIVATE)
