#include <stdio.h>
#include <string.h>

#include "fractura_markdown.h"

static int failures = 0;

#define CHECK(condition) \
	do { \
		if (!(condition)) { \
			fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__, __LINE__, #condition); \
			failures++; \
		} \
	} while (0)

static int bytes_equal(const uint8_t *bytes, size_t len, const char *expected) {
	return bytes != NULL && len == strlen(expected) && memcmp(bytes, expected, len) == 0;
}

static int bytes_contain(const uint8_t *bytes, size_t len, const char *needle) {
	size_t needle_len = strlen(needle);

	for (size_t offset = 0; bytes != NULL && offset + needle_len <= len; offset++) {
		if (memcmp(bytes + offset, needle, needle_len) == 0) {
			return 1;
		}
	}

	return 0;
}

static int parse(FmdParser *parser, const char *input, uint32_t features, uint32_t flags, uint32_t limits) {
	return fmd_parse(parser, (const uint8_t *)input, strlen(input), features, flags, limits);
}

int main(void) {
	CHECK(fmd_abi_version() == FMD_ABI_VERSION);

	FmdParser *parser = fmd_parser_new(NULL, 0);

	CHECK(parser != NULL);
	CHECK(fmd_parser_rule_count(parser) == 0);

	CHECK(parse(parser, "**hi** <@1>", FMD_FEATURES_ALL, FMD_FLAG_JSON, 0) == FMD_STATUS_OK);
	CHECK(bytes_equal(fmd_result_json(parser), fmd_result_json_len(parser),
		"[{\"type\":\"paragraph\",\"value\":[{\"type\":\"bold\",\"value\":[{\"type\":\"text\",\"value\":\"hi\"}]},"
		"{\"type\":\"text\",\"value\":\" \"},{\"type\":\"mention\",\"value\":{\"type\":\"user\",\"value\":\"1\"}}]}]"));

	CHECK(parse(parser, "**hi** <@1>", FMD_FEATURES_ALL & ~FMD_FEATURE_BOLD & ~FMD_FEATURE_MENTIONS, FMD_FLAG_JSON, 0) ==
		FMD_STATUS_OK);
	CHECK(bytes_equal(fmd_result_json(parser), fmd_result_json_len(parser),
		"[{\"type\":\"paragraph\",\"value\":[{\"type\":\"text\",\"value\":\"**hi** <@1>\"}]}]"));

	uint32_t positions = FMD_FLAG_JSON | FMD_FLAG_POSITIONS | FMD_FLAG_UNIT(FMD_UNIT_CHARS);

	CHECK(parse(parser, "\xF0\x9F\x98\x80 **b**", FMD_FEATURES_ALL, positions, FMD_LIMITS(4, 8)) == FMD_STATUS_OK);
	CHECK(bytes_contain(fmd_result_json(parser), fmd_result_json_len(parser), "\"start\":2,\"end\":7,\"innerStart\":4,\"innerEnd\":5"));

	CHECK(parse(parser, "# a", FMD_FEATURES_ALL, FMD_FLAG_POSITIONS | FMD_FLAG_UNIT(FMD_UNIT_UTF16), 0) == FMD_STATUS_OK);
	CHECK(fmd_result_words(parser) != NULL && fmd_result_words_len(parser) > 0);

	CHECK(fmd_parse(parser, (const uint8_t *)"\xFF\xFE", 2, FMD_FEATURES_ALL, 0, 0) == FMD_STATUS_INVALID_UTF8);
	CHECK(fmd_parse(NULL, (const uint8_t *)"a", 1, FMD_FEATURES_ALL, 0, 0) == FMD_STATUS_NULL);

	fmd_parser_free(parser);

	const char *rules = "[{\"name\":\"highlight\",\"kind\":\"delimiter\",\"delimiter\":\"==\"}]";

	parser = fmd_parser_new((const uint8_t *)rules, strlen(rules));

	size_t len = 0;

	CHECK(parser != NULL);
	CHECK(fmd_parser_rule_count(parser) == 1);

	const uint8_t *name = fmd_parser_rule_name(parser, 0, &len);

	CHECK(bytes_equal(name, len, "highlight"));
	CHECK(fmd_parser_rule_name(parser, 1, &len) == NULL && len == 0);
	CHECK(parse(parser, "==x==", FMD_FEATURES_ALL, FMD_FLAG_JSON, 0) == FMD_STATUS_OK);
	CHECK(bytes_contain(fmd_result_json(parser), fmd_result_json_len(parser), "\"rule\":\"highlight\""));

	fmd_parser_free(parser);

	const char *invalid = "{\"name\":\"bold\",\"kind\":\"delimiter\",\"delimiter\":\"==\"}";

	CHECK(fmd_parser_new((const uint8_t *)invalid, strlen(invalid)) == NULL);

	const uint8_t *error = fmd_last_error(&len);

	CHECK(bytes_contain(error, len, "bold"));

	uint8_t *buffer = fmd_alloc(16);

	CHECK(buffer != NULL);
	fmd_free(buffer, 16);
	CHECK(fmd_alloc(0) == NULL);

	if (failures > 0) {
		fprintf(stderr, "%d check(s) failed\n", failures);
		return 1;
	}

	puts("fractura_markdown C smoke test passed");
	return 0;
}
