/*
 * C ABI for the Fractura markdown parser (libfractura_markdown and
 * parser.wasm).
 *
 * All strings are UTF-8 and not NUL-terminated; lengths are in bytes.
 *
 * A parser handle owns its output buffers: each fmd_parse overwrites them,
 * and pointers returned by the fmd_result_* functions stay valid until the
 * next fmd_parse on that handle or fmd_parser_free. A handle must not be used
 * from two threads at once. The last error is tracked per thread.
 */
#ifndef FRACTURA_MARKDOWN_H
#define FRACTURA_MARKDOWN_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Bumped whenever the exported functions or the binary format change. */
#define FMD_ABI_VERSION 2u

/* fmd_parse flags. */
#define FMD_FLAG_INLINE_ONLY (1u << 0)
#define FMD_FLAG_POSITIONS (1u << 1)
#define FMD_FLAG_JSON (1u << 2)

/*
 * Offset unit for positions, stored in flags bits 3-4:
 * flags = FMD_FLAG_POSITIONS | FMD_FLAG_UNIT(FMD_UNIT_UTF16).
 */
#define FMD_UNIT_SHIFT 3u
#define FMD_UNIT_BYTES 0u
#define FMD_UNIT_UTF16 1u
#define FMD_UNIT_CHARS 2u
#define FMD_FLAG_UNIT(unit) ((uint32_t)(unit) << FMD_UNIT_SHIFT)

/*
 * Packs the limits argument: max list depth in bits 0-7, max inline
 * (formatting) depth in bits 8-23. 0 keeps the default for either.
 */
#define FMD_LIMITS(max_list_depth, max_inline_depth) \
	(((uint32_t)(max_list_depth) & 0xFFu) | (((uint32_t)(max_inline_depth) & 0xFFFFu) << 8))

/* fmd_parse return codes. */
#define FMD_STATUS_OK 0
#define FMD_STATUS_INVALID_UTF8 1
#define FMD_STATUS_INVALID_RULES 2
#define FMD_STATUS_PANIC 3
#define FMD_STATUS_NULL 4

/* Feature bits for fmd_parse. Disabled syntax stays literal text. */
#define FMD_FEATURE_HEADINGS (1u << 0)
#define FMD_FEATURE_SUBTEXT (1u << 1)
#define FMD_FEATURE_LISTS (1u << 2)
#define FMD_FEATURE_BLOCK_QUOTES (1u << 3)
#define FMD_FEATURE_CODE_BLOCKS (1u << 4)
#define FMD_FEATURE_INLINE_CODE (1u << 5)
#define FMD_FEATURE_BOLD (1u << 6)
#define FMD_FEATURE_ITALIC (1u << 7)
#define FMD_FEATURE_UNDERLINE (1u << 8)
#define FMD_FEATURE_STRIKETHROUGH (1u << 9)
#define FMD_FEATURE_SPOILERS (1u << 10)
#define FMD_FEATURE_MASKED_LINKS (1u << 11)
#define FMD_FEATURE_URLS (1u << 12)
#define FMD_FEATURE_MENTIONS (1u << 13)
#define FMD_FEATURE_CUSTOM_EMOJI (1u << 14)
#define FMD_FEATURE_UNICODE_EMOJI (1u << 15)
#define FMD_FEATURE_TIMESTAMPS (1u << 16)
#define FMD_FEATURE_CUSTOM_RULES (1u << 17)
#define FMD_FEATURE_TABLES (1u << 18)
#define FMD_FEATURE_IMAGES (1u << 19)
#define FMD_FEATURE_ALERTS (1u << 20)
#define FMD_FEATURES_ALL ((1u << 21) - 1u)
/* Every feature but the opt-in ones (images, alerts). */
#define FMD_FEATURES_DEFAULT (FMD_FEATURES_ALL & ~FMD_FEATURE_IMAGES & ~FMD_FEATURE_ALERTS)

typedef struct FmdParser FmdParser;

uint32_t fmd_abi_version(void);

/* Allocates len bytes for the caller to fill (the WASM host passes input this way). Returns NULL when len is 0. */
uint8_t *fmd_alloc(size_t len);

/* Frees memory from fmd_alloc; len must match the allocation. */
void fmd_free(uint8_t *ptr, size_t len);

/*
 * Creates a parser. rules is a JSON rule spec (an object or array), or
 * rules_len 0 for the built-in syntax only. Returns NULL on invalid rules;
 * see fmd_last_error.
 */
FmdParser *fmd_parser_new(const uint8_t *rules, size_t rules_len);

void fmd_parser_free(FmdParser *parser);

/*
 * Parses input. features is a set of FMD_FEATURE_* bits, flags combines
 * FMD_FLAG_* with FMD_FLAG_UNIT, and limits comes from FMD_LIMITS. With
 * FMD_FLAG_JSON the result is read with fmd_result_json, otherwise with
 * fmd_result_words and fmd_result_strings. Returns an FMD_STATUS_* code.
 */
int32_t fmd_parse(FmdParser *parser, const uint8_t *input, size_t input_len, uint32_t features, uint32_t flags,
	uint32_t limits);

const uint32_t *fmd_result_words(const FmdParser *parser);
size_t fmd_result_words_len(const FmdParser *parser);
const uint8_t *fmd_result_strings(const FmdParser *parser);
size_t fmd_result_strings_len(const FmdParser *parser);
const uint8_t *fmd_result_json(const FmdParser *parser);
size_t fmd_result_json_len(const FmdParser *parser);

/* Number of custom rules, which the binary format references by index. */
size_t fmd_parser_rule_count(const FmdParser *parser);

/* Name of custom rule index, or NULL (with *len 0) when out of range. */
const uint8_t *fmd_parser_rule_name(const FmdParser *parser, size_t index, size_t *len);

/* Message for the last failure on this thread. */
const uint8_t *fmd_last_error(size_t *len);

#ifdef __cplusplus
}
#endif

#endif
