/** Inputs covering every construct, shared by the host tests. */
export const CASES = [
	"",
	"plain",
	"**b** *i* __u__ ~~s~~ ||sp|| `c`",
	"### -# hi\n-# ### hi",
	"> quote **x**\n> more\n\n>>> rest\nof it",
	"- a\n  - b\n- c\n\n3. x\n4. y",
	"```js\nconst a = 1;\n```\nafter",
	"[link *x*](https://x.com) <https://y.com> https://z.com/a_(b).",
	"<@1> <@&2> <#3> </ban user:5> @everyone @here",
	"<:wave:1> <a:dance:2> 👋🏽 👨‍👩‍👧 ©️ é",
	"<t:1700000000:R> <t:-5>",
	"\\*esc\\* ¯\\_(ツ)_/¯",
	"𝔘𝔫𝔦𝔠𝔬𝔡𝔢 **𝔟𝔬𝔩𝔡** 😀\n> 😀 *é*",
	"| a | **é** | c |\n|:--|:-:|--:|\n| 1 | `x\\|y` |\n| | 😀 | 3 | 4\nafter",
	"> h | 😀\n> -|-\n> x | y",
];
