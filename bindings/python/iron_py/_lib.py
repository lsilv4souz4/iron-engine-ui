"""Locates the iron_ffi shared library and declares every function of its C ABI.

Signatures mirror `crates/iron-ffi/src/abi.rs`. Nothing here is public API;
use `iron_py.App` instead.
"""

from __future__ import annotations

import ctypes
import os
import sys
from ctypes import (
    CDLL,
    CFUNCTYPE,
    POINTER,
    Structure,
    c_char_p,
    c_double,
    c_int,
    c_size_t,
    c_uint32,
    c_void_p,
)
from typing import Any, Callable, Optional

ENV_VAR = "IRON_FFI_LIB"
# Checked in order; IRON_FFI_DLL is an alias.
ENV_VARS = (ENV_VAR, "IRON_FFI_DLL")

# `iron_abi_version()` this binding was written for (crates/iron-ffi).
EXPECTED_ABI_VERSION = 1

# IronStatus values (abi.rs).
IRON_OK = 0
IRON_ERR_NULL = 1
IRON_ERR_UTF8 = 2
IRON_ERR_PARSE = 3
IRON_ERR_SCHEMA = 4
IRON_ERR_NOT_FOUND = 5
IRON_ERR_TYPE = 6
IRON_ERR_THREAD = 7
IRON_ERR_NO_SCREEN = 8
IRON_ERR_BUFFER = 9
IRON_ERR_IO = 10
IRON_ERR_RUNTIME = 11
IRON_ERR_PANIC = 12
IRON_ERR_INVALID = 13
IRON_ERR_BUSY = 14

STATUS_NAMES = {
    IRON_OK: "OK",
    IRON_ERR_NULL: "NULL",
    IRON_ERR_UTF8: "UTF8",
    IRON_ERR_PARSE: "PARSE",
    IRON_ERR_SCHEMA: "SCHEMA",
    IRON_ERR_NOT_FOUND: "NOT_FOUND",
    IRON_ERR_TYPE: "TYPE",
    IRON_ERR_THREAD: "THREAD",
    IRON_ERR_NO_SCREEN: "NO_SCREEN",
    IRON_ERR_BUFFER: "BUFFER",
    IRON_ERR_IO: "IO",
    IRON_ERR_RUNTIME: "RUNTIME",
    IRON_ERR_PANIC: "PANIC",
    IRON_ERR_INVALID: "INVALID",
    IRON_ERR_BUSY: "BUSY",
}


class IronError(RuntimeError):
    """A call into iron_ffi returned a non-zero status."""

    def __init__(self, status: int, message: str = ""):
        self.status = status
        self.message = message
        name = STATUS_NAMES.get(status, str(status))
        super().__init__("%s: %s" % (name, message) if message else name)


class LibraryNotFound(OSError):
    """The iron_ffi shared library could not be located."""


class AbiMismatch(RuntimeError):
    """The library was found but is not the iron_ffi ABI these bindings need
    (another version, or a file that is not iron_ffi at all)."""


class IronEvent(Structure):
    """`IronEvent` from abi.rs. The strings are valid only during the callback."""

    _fields_ = [
        ("kind", c_uint32),
        ("source", c_char_p),
        ("action", c_char_p),
        ("value", c_char_p),
    ]


# void (*)(IronApp *app, const IronEvent *event, void *user_data)
IronEventCallback = CFUNCTYPE(None, c_void_p, POINTER(IronEvent), c_void_p)


def _library_names() -> list:
    if sys.platform == "win32":
        return ["iron_ffi.dll"]
    if sys.platform == "darwin":
        return ["libiron_ffi.dylib"]
    return ["libiron_ffi.so"]


def _search_dirs() -> list:
    package_dir = os.path.dirname(os.path.abspath(__file__))
    # The current directory is deliberately not searched: a stray (or planted)
    # iron_ffi library there would be loaded into the process.
    dirs = [package_dir]
    # bindings/python -> bindings -> repo root (and a little further up).
    ancestor = package_dir
    for _ in range(3):
        ancestor = os.path.dirname(ancestor)
        dirs.append(os.path.join(ancestor, "target", "release"))
        dirs.append(os.path.join(ancestor, "target", "debug"))
    target = os.environ.get("CARGO_TARGET_DIR")
    if target:
        dirs.append(os.path.join(target, "release"))
        dirs.append(os.path.join(target, "debug"))
    return dirs


def find_library() -> Optional[str]:
    """Path of the library, or None. `IRON_FFI_LIB` (or its alias
    `IRON_FFI_DLL`) wins when it is set."""
    for var in ENV_VARS:
        explicit = os.environ.get(var)
        if explicit:
            if os.path.isfile(explicit):
                return os.path.abspath(explicit)
            raise LibraryNotFound("%s points to a missing file: %s" % (var, explicit))
    for directory in _search_dirs():
        for name in _library_names():
            candidate = os.path.join(directory, name)
            if os.path.isfile(candidate):
                return os.path.abspath(candidate)
    return None


_lib: Optional[CDLL] = None


def load() -> CDLL:
    """Loads the library once and declares the argument and result types."""
    global _lib
    if _lib is not None:
        return _lib
    path = find_library()
    if path is None:
        raise LibraryNotFound(
            "iron_ffi library not found. Build it with "
            "`cargo build -p iron-ffi --release` or set %s." % ENV_VAR
        )
    lib = CDLL(path)
    _check_abi(lib, path)
    _declare(lib)
    _lib = lib
    return lib


def _check_abi(lib: CDLL, path: str) -> None:
    """Refuses a library that does not speak the ABI these bindings declare."""
    try:
        probe = lib.iron_abi_version
    except AttributeError:
        raise AbiMismatch(
            "%s does not export iron_abi_version: it is not an iron_ffi library "
            "(or it was built from a much older version). Rebuild it with "
            "`cargo build -p iron-ffi --release` or fix %s." % (path, ENV_VAR)
        ) from None
    probe.restype = c_uint32
    probe.argtypes = []
    found = int(probe())
    if found != EXPECTED_ABI_VERSION:
        raise AbiMismatch(
            "%s has ABI version %d, but these bindings need version %d. "
            "Use a library built from the same revision." % (path, found, EXPECTED_ABI_VERSION)
        )


def _declare(lib: CDLL) -> None:
    def fn(name: str, restype: Any, argtypes: list) -> Callable:
        func = getattr(lib, name)
        func.restype = restype
        func.argtypes = argtypes
        return func

    # Library
    fn("iron_abi_version", c_uint32, [])
    fn("iron_version", c_char_p, [])
    fn("iron_last_error", c_size_t, [c_void_p, c_size_t])
    fn("iron_last_status", c_int, [])

    # App lifetime
    fn("iron_app_new", c_int, [c_char_p, c_uint32, c_uint32, POINTER(c_void_p)])
    fn("iron_app_free", None, [c_void_p])

    # Screens
    fn("iron_app_load_json", c_int, [c_void_p, c_char_p])
    fn("iron_app_load_toml", c_int, [c_void_p, c_char_p])
    fn("iron_app_load_file", c_int, [c_void_p, c_char_p])
    fn("iron_app_set_hot_reload", c_int, [c_void_p, c_int])

    # Events
    fn("iron_app_set_callback", c_int, [c_void_p, IronEventCallback, c_void_p])
    fn("iron_app_activate", c_int, [c_void_p, c_char_p])

    # Values
    fn("iron_app_set_text", c_int, [c_void_p, c_char_p, c_char_p])
    fn("iron_app_set_bool", c_int, [c_void_p, c_char_p, c_int])
    fn("iron_app_set_number", c_int, [c_void_p, c_char_p, c_double])
    fn(
        "iron_app_get_text",
        c_int,
        [c_void_p, c_char_p, c_void_p, c_size_t, POINTER(c_size_t)],
    )
    fn("iron_app_get_bool", c_int, [c_void_p, c_char_p, POINTER(c_int)])
    fn("iron_app_get_number", c_int, [c_void_p, c_char_p, POINTER(c_double)])

    # Navigation
    fn("iron_app_navigate", c_int, [c_void_p, c_char_p])
    fn(
        "iron_app_current_page",
        c_int,
        [c_void_p, c_void_p, c_size_t, POINTER(c_size_t)],
    )

    # Theme
    fn("iron_app_set_theme_seed", c_int, [c_void_p, c_uint32])
    fn("iron_app_set_theme_variant", c_int, [c_void_p, c_uint32])
    fn("iron_app_set_dark", c_int, [c_void_p, c_int])
    fn("iron_app_set_contrast", c_int, [c_void_p, c_uint32])
    fn("iron_app_set_theme_preset", c_int, [c_void_p, c_char_p])

    # Run loop
    fn("iron_app_run", c_int, [c_void_p])
    fn("iron_app_request_exit", c_int, [c_void_p])


def abi_version() -> int:
    """`iron_abi_version()` of the loaded library."""
    return int(load().iron_abi_version())


def version() -> str:
    """Version string of the loaded library."""
    raw = load().iron_version()
    return raw.decode("utf-8") if raw else ""


def last_status() -> int:
    """Status code of the last call on this thread (`IRON_OK` before any call)."""
    return int(load().iron_last_status())


def last_error() -> str:
    """Message of the last failed call on this thread."""
    lib = load()
    size = lib.iron_last_error(None, 0)
    if size == 0:
        return ""
    buf = ctypes.create_string_buffer(size + 1)
    lib.iron_last_error(ctypes.cast(buf, c_void_p), size + 1)
    return buf.value.decode("utf-8", "replace")


__all__ = [
    "ENV_VAR",
    "IRON_OK",
    "IRON_ERR_BUFFER",
    "IRON_ERR_NOT_FOUND",
    "IRON_ERR_TYPE",
    "IRON_ERR_BUSY",
    "IronError",
    "IronEvent",
    "IronEventCallback",
    "AbiMismatch",
    "LibraryNotFound",
    "abi_version",
    "find_library",
    "last_error",
    "last_status",
    "load",
    "version",
]
