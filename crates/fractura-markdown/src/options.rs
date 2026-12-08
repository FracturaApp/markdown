//! Parse options.

/// Syntax that can be switched off per parse. Disabled syntax stays literal text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Features(u32);

impl Features {
	pub const HEADINGS: Features = Features(1 << 0);
	pub const SUBTEXT: Features = Features(1 << 1);
	pub const LISTS: Features = Features(1 << 2);
	pub const BLOCK_QUOTES: Features = Features(1 << 3);
	pub const CODE_BLOCKS: Features = Features(1 << 4);
	pub const INLINE_CODE: Features = Features(1 << 5);
	pub const BOLD: Features = Features(1 << 6);
	pub const ITALIC: Features = Features(1 << 7);
	pub const UNDERLINE: Features = Features(1 << 8);
	pub const STRIKETHROUGH: Features = Features(1 << 9);
	pub const SPOILERS: Features = Features(1 << 10);
	pub const MASKED_LINKS: Features = Features(1 << 11);
	/// Bare `https://` URLs and `<https://…>` autolinks.
	pub const URLS: Features = Features(1 << 12);
	/// User, role and channel mentions, `@everyone`, `@here` and command mentions.
	pub const MENTIONS: Features = Features(1 << 13);
	pub const CUSTOM_EMOJI: Features = Features(1 << 14);
	pub const UNICODE_EMOJI: Features = Features(1 << 15);
	pub const TIMESTAMPS: Features = Features(1 << 16);
	/// Rules registered on the [`crate::Parser`].
	pub const CUSTOM_RULES: Features = Features(1 << 17);
	/// Pipe tables with a `---` delimiter row.
	pub const TABLES: Features = Features(1 << 18);
	/// `![alt](source)` images. Opt-in: not in [`Features::DEFAULT`].
	pub const IMAGES: Features = Features(1 << 19);
	/// `> [!NOTE]` alerts: a quote whose first line names its kind. Opt-in: not in [`Features::DEFAULT`].
	pub const ALERTS: Features = Features(1 << 20);

	pub const NONE: Features = Features(0);
	pub const ALL: Features = Features((1 << 21) - 1);
	/// Everything but the opt-in syntax: what a parse gets unless it asks for more.
	pub const DEFAULT: Features = Features::ALL.without(Features::IMAGES).without(Features::ALERTS);

	/// Feature names in bit order, as used by the FFI and JS options.
	pub const NAMES: [&'static str; 21] = [
		"headings",
		"subtext",
		"lists",
		"blockQuotes",
		"codeBlocks",
		"inlineCode",
		"bold",
		"italic",
		"underline",
		"strikethrough",
		"spoilers",
		"maskedLinks",
		"urls",
		"mentions",
		"customEmoji",
		"unicodeEmoji",
		"timestamps",
		"customRules",
		"tables",
		"images",
		"alerts",
	];

	pub const fn from_bits(bits: u32) -> Features {
		Features(bits & Features::ALL.0)
	}

	pub const fn bits(self) -> u32 {
		self.0
	}

	#[inline(always)]
	pub const fn contains(self, other: Features) -> bool {
		self.0 & other.0 == other.0
	}

	#[must_use]
	pub const fn with(self, other: Features) -> Features {
		Features(self.0 | other.0)
	}

	#[must_use]
	pub const fn without(self, other: Features) -> Features {
		Features(self.0 & !other.0)
	}
}

impl Default for Features {
	fn default() -> Features {
		Features::DEFAULT
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
	pub features: Features,
	/// Parse the whole input as a single paragraph: no headings, lists,
	/// quotes or blank-line splitting.
	pub inline_only: bool,
	/// Deepest list nesting; deeper markers stay text.
	pub max_list_depth: u8,
	/// Deepest formatting nesting (bold, italic, spoilers…); deeper
	/// formatting is flattened into its parent.
	pub max_inline_depth: u16,
	/// Record where every construct starts and ends, for editors and
	/// [`crate::NodeRef::source_range`]. Costs 8 bytes per node.
	pub positions: bool,
}

impl Default for Options {
	fn default() -> Options {
		Options {
			features: Features::DEFAULT,
			inline_only: false,
			max_list_depth: 10,
			max_inline_depth: 32,
			positions: false,
		}
	}
}
