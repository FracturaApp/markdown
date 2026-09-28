import unittest

from fractura_markdown import FEATURE_NAMES, MarkdownError, Parser, parse

RULES = [
    {"name": "highlight", "kind": "delimiter", "delimiter": "=="},
    {"name": "ticket", "kind": "inline", "pattern": "#([A-Z]+)-(\\d+)"},
]


def paragraph(*value):
    return [{"type": "paragraph", "value": list(value)}]


class ParseTest(unittest.TestCase):
    def test_parses_built_in_syntax(self):
        self.assertEqual(
            parse("**hi** <@1>"),
            paragraph(
                {"type": "bold", "value": [{"type": "text", "value": "hi"}]},
                {"type": "text", "value": " "},
                {"type": "mention", "value": {"type": "user", "value": "1"}},
            ),
        )

    def test_positions_are_str_indices(self):
        text = "😀 ||é **b**||"
        [block] = parse(text, positions=True)
        spoiler = block["value"][2]
        bold = spoiler["value"][1]

        self.assertEqual(spoiler["type"], "spoiler")
        self.assertEqual(text[spoiler["span"]["start"] : spoiler["span"]["end"]], "||é **b**||")
        self.assertEqual(text[bold["span"]["start"] : bold["span"]["end"]], "**b**")
        self.assertEqual(text[bold["span"]["innerStart"] : bold["span"]["innerEnd"]], "b")

    def test_positions_are_omitted_by_default(self):
        self.assertNotIn("span", parse("a")[0])

    def test_features_can_be_switched_off(self):
        self.assertEqual(
            parse("**a** <@1>", features={"bold": False, "mentions": False}),
            paragraph({"type": "text", "value": "**a** <@1>"}),
        )

    def test_unknown_feature_is_rejected(self):
        with self.assertRaises(ValueError):
            parse("a", features={"bolt": False})

    def test_inline_only_ignores_block_syntax(self):
        self.assertEqual(parse("# a\n- b", inline_only=True), paragraph({"type": "text", "value": "# a\n- b"}))

    def test_limits(self):
        nested = "- a\n  - b\n    - c"

        self.assertNotEqual(parse(nested, max_list_depth=1), parse(nested))

        with self.assertRaises(ValueError):
            parse("a", max_list_depth=256)

    def test_feature_names_match_the_library_order(self):
        self.assertEqual(len(FEATURE_NAMES), 19)
        self.assertEqual(FEATURE_NAMES[0], "headings")
        self.assertEqual(FEATURE_NAMES[-1], "tables")


class ParserTest(unittest.TestCase):
    def test_custom_rules(self):
        with Parser(RULES) as parser:
            self.assertEqual(parser.rule_names, ["highlight", "ticket"])

            [block] = parser.parse("==hot== #CORE-1")
            highlight, _, ticket = block["value"]

            self.assertEqual(highlight["value"]["rule"], "highlight")
            self.assertEqual(highlight["value"]["content"], [{"type": "text", "value": "hot"}])
            self.assertEqual(ticket["value"]["rule"], "ticket")
            self.assertEqual(ticket["value"]["captures"], ["#CORE-1", "CORE", "1"])

    def test_custom_rules_can_be_switched_off(self):
        with Parser(RULES) as parser:
            self.assertEqual(
                parser.parse("==a==", features={"customRules": False}),
                paragraph({"type": "text", "value": "==a=="}),
            )

    def test_invalid_rules_raise(self):
        with self.assertRaisesRegex(MarkdownError, "bold"):
            Parser([{"name": "bold", "kind": "delimiter", "delimiter": "=="}])

    def test_closed_parser_raises(self):
        parser = Parser()
        parser.close()
        parser.close()

        with self.assertRaises(MarkdownError):
            parser.parse("a")


if __name__ == "__main__":
    unittest.main()
