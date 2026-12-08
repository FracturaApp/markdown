"""Python bindings for the Fractura markdown parser (libfractura_markdown)."""

from __future__ import annotations

import ctypes
import json
import os
import sys
import threading
import weakref
from pathlib import Path
from typing import Any

__all__ = ["ABI_VERSION", "FEATURE_NAMES", "MarkdownError", "Parser", "parse"]

ABI_VERSION = 3

FEATURE_NAMES = (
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
)

_OPT_IN_FEATURES = ("images", "alerts")
_DEFAULT_FEATURES = ((1 << len(FEATURE_NAMES)) - 1) & ~sum(1 << FEATURE_NAMES.index(name) for name in _OPT_IN_FEATURES)
_FLAG_INLINE_ONLY = 1 << 0
_FLAG_POSITIONS = 1 << 1
_FLAG_JSON = 1 << 2
_UNIT_CHARS = 2 << 3

if sys.platform == "win32":
    _LIBRARY_NAME = "fractura_markdown.dll"
elif sys.platform == "darwin":
    _LIBRARY_NAME = "libfractura_markdown.dylib"
else:
    _LIBRARY_NAME = "libfractura_markdown.so"


class MarkdownError(Exception):
    pass


def _find_library() -> str:
    override = os.environ.get("FRACTURA_MARKDOWN_LIB")

    if override:
        return override

    module_dir = Path(__file__).resolve().parent

    built = module_dir.parent.parent.parent / "packages" / "markdown" / "dist" / "native" / _LIBRARY_NAME

    for candidate in (module_dir / _LIBRARY_NAME, built):
        if candidate.is_file():
            return str(candidate)

    raise MarkdownError(
        f"{_LIBRARY_NAME} not found; set FRACTURA_MARKDOWN_LIB or build it with `bun run build`"
    )


def _load() -> ctypes.CDLL:
    library = ctypes.CDLL(_find_library())
    size_pointer = ctypes.POINTER(ctypes.c_size_t)

    signatures = {
        "fmd_abi_version": (ctypes.c_uint32, []),
        "fmd_parser_new": (ctypes.c_void_p, [ctypes.c_char_p, ctypes.c_size_t]),
        "fmd_parser_free": (None, [ctypes.c_void_p]),
        "fmd_parse": (
            ctypes.c_int32,
            [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_size_t, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_uint32],
        ),
        "fmd_result_json": (ctypes.c_void_p, [ctypes.c_void_p]),
        "fmd_result_json_len": (ctypes.c_size_t, [ctypes.c_void_p]),
        "fmd_parser_rule_count": (ctypes.c_size_t, [ctypes.c_void_p]),
        "fmd_parser_rule_name": (ctypes.c_void_p, [ctypes.c_void_p, ctypes.c_size_t, size_pointer]),
        "fmd_last_error": (ctypes.c_void_p, [size_pointer]),
    }

    for name, (restype, argtypes) in signatures.items():
        function = getattr(library, name)
        function.restype = restype
        function.argtypes = argtypes

    version = library.fmd_abi_version()

    if version != ABI_VERSION:
        raise MarkdownError(f"{_LIBRARY_NAME} has ABI v{version}; these bindings need v{ABI_VERSION}")

    return library


_lib = _load()


def _read(pointer: int | None, length: int) -> str:
    return ctypes.string_at(pointer, length).decode("utf-8") if length else ""


def _last_error() -> str:
    length = ctypes.c_size_t()
    pointer = _lib.fmd_last_error(ctypes.byref(length))

    return _read(pointer, length.value)


def _feature_bits(features: dict[str, bool] | None) -> int:
    bits = _DEFAULT_FEATURES

    for name, enabled in (features or {}).items():
        if name not in FEATURE_NAMES:
            raise ValueError(f"unknown markdown feature {name!r}")

        if enabled:
            bits |= 1 << FEATURE_NAMES.index(name)
        else:
            bits &= ~(1 << FEATURE_NAMES.index(name))

    return bits


def _limit(value: int | None, name: str, maximum: int) -> int:
    if value is None:
        return 0

    if not 1 <= value <= maximum:
        raise ValueError(f"{name} must be between 1 and {maximum}")

    return value


class Parser:
    """A parser with optional custom rules. Safe to share between threads."""

    def __init__(self, rules: list[dict[str, Any]] | None = None) -> None:
        spec = json.dumps(rules).encode("utf-8") if rules else b""
        handle = _lib.fmd_parser_new(spec, len(spec))

        if not handle:
            raise MarkdownError(f"invalid markdown rules: {_last_error()}")

        self._handle = handle
        self._lock = threading.Lock()
        self._finalizer = weakref.finalize(self, _lib.fmd_parser_free, handle)
        self.rule_names = [self._rule_name(index) for index in range(_lib.fmd_parser_rule_count(handle))]

    def _rule_name(self, index: int) -> str:
        length = ctypes.c_size_t()
        pointer = _lib.fmd_parser_rule_name(self._handle, index, ctypes.byref(length))

        return _read(pointer, length.value)

    def parse(
        self,
        text: str,
        *,
        features: dict[str, bool] | None = None,
        positions: bool = False,
        inline_only: bool = False,
        max_list_depth: int | None = None,
        max_inline_depth: int | None = None,
    ) -> list[dict[str, Any]]:
        """Parses `text` into blocks. With `positions`, spans are str indices into `text`."""
        encoded = text.encode("utf-8")
        flags = _FLAG_JSON | _UNIT_CHARS
        flags |= _FLAG_POSITIONS if positions else 0
        flags |= _FLAG_INLINE_ONLY if inline_only else 0
        limits = _limit(max_list_depth, "max_list_depth", 0xFF) | (
            _limit(max_inline_depth, "max_inline_depth", 0xFFFF) << 8
        )
        feature_bits = _feature_bits(features)

        with self._lock:
            if not self._finalizer.alive:
                raise MarkdownError("parser is closed")

            status = _lib.fmd_parse(self._handle, encoded, len(encoded), feature_bits, flags, limits)

            if status != 0:
                raise MarkdownError(f"markdown parse failed: {_last_error()}")

            output = _read(_lib.fmd_result_json(self._handle), _lib.fmd_result_json_len(self._handle))

        return json.loads(output)

    def close(self) -> None:
        with self._lock:
            self._finalizer()

    def __enter__(self) -> Parser:
        return self

    def __exit__(self, *_: object) -> None:
        self.close()


_default_parser: Parser | None = None
_default_parser_lock = threading.Lock()


def parse(
    text: str,
    *,
    features: dict[str, bool] | None = None,
    positions: bool = False,
    inline_only: bool = False,
    max_list_depth: int | None = None,
    max_inline_depth: int | None = None,
) -> list[dict[str, Any]]:
    """Parses `text` with the built-in syntax."""
    global _default_parser

    with _default_parser_lock:
        if _default_parser is None:
            _default_parser = Parser()

    return _default_parser.parse(
        text,
        features=features,
        positions=positions,
        inline_only=inline_only,
        max_list_depth=max_list_depth,
        max_inline_depth=max_inline_depth,
    )
