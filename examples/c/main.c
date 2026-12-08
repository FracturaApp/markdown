// Parses the first argument and prints its tree as JSON.
//
//   make && ./parse '**hi** <@1>'

#include <stdio.h>
#include <string.h>

#include "fractura_markdown.h"

int main(int argc, char **argv) {
	const char *input = argc > 1 ? argv[1] : "**hi** <@1>";
	FmdParser *parser = fmd_parser_new(NULL, 0);
	uint32_t features = FMD_FEATURES_DEFAULT | FMD_FEATURE_IMAGES;

	if (fmd_parse(parser, (const uint8_t *)input, strlen(input), features, FMD_FLAG_JSON, 0) != FMD_STATUS_OK) {
		size_t len;
		const uint8_t *message = fmd_last_error(&len);

		fprintf(stderr, "%.*s\n", (int)len, (const char *)message);
		fmd_parser_free(parser);
		return 1;
	}

	fwrite(fmd_result_json(parser), 1, fmd_result_json_len(parser), stdout);
	putchar('\n');
	fmd_parser_free(parser);
	return 0;
}
