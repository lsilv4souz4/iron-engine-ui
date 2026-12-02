"""Pythonic API over the iron_ffi C ABI.

Threading: an App must be used only on the thread that created it (the UI
thread). `run()` blocks until the window closes and can be called once per
process.
"""

from __future__ import annotations

import ctypes
import enum
import json
import os
import re
import sys
import traceback
import weakref
from ctypes import byref, c_double, c_int, c_size_t, c_void_p
from dataclasses import dataclass
from typing import Any, Callable, Dict, List, Optional, Union

from . import _lib
from ._lib import IRON_ERR_BUFFER, IronError, IronEvent, IronEventCallback


class EventKind(enum.IntEnum):
    CLICK = 1
    CHANGE = 2
    SUBMIT = 3
    NAVIGATE = 4


class Variant(enum.IntEnum):
    """Material color variants; the value is the C ABI index."""

    TONAL_SPOT = 0
    NEUTRAL = 1
    VIBRANT = 2
    EXPRESSIVE = 3
    FIDELITY = 4
    CONTENT = 5
    RAINBOW = 6
    FRUIT_SALAD = 7
    MONOCHROME = 8


class Contrast(enum.IntEnum):
    STANDARD = 0
    MEDIUM = 1
    HIGH = 2


@dataclass(frozen=True)
class Event:
    """An event raised by the screen. `source` is the node id (or the state
    key for `CHANGE`, the page id for `NAVIGATE`); `value` is the current
    value as text (`"true"`/`"false"`, a number, or the text)."""

    kind: EventKind
    source: str
    action: str
    value: str


Handler = Callable[[Event], Any]

_HEX_COLOR = re.compile(r"^#?([0-9a-fA-F]{6})$")


def abi_version() -> int:
    return _lib.abi_version()


def version() -> str:
    return _lib.version()


def _enc(text: Union[str, bytes]) -> bytes:
    data = text.encode("utf-8") if isinstance(text, str) else bytes(text)
    if b"\0" in data:
        raise ValueError("strings passed to iron_ffi cannot contain NUL bytes")
    return data


def _dec(raw: Optional[bytes]) -> str:
    return raw.decode("utf-8", "replace") if raw else ""


def _check(status: int) -> None:
    if status != 0:
        raise IronError(status, _lib.last_error())


def _u32(name: str, value: Any) -> int:
    """An int that fits `c_uint32`. ctypes would silently wrap anything bigger
    (2**32 + 320 becomes 320), so the range is checked here."""
    if isinstance(value, bool) or not isinstance(value, int):
        raise TypeError("%s must be an int, not %s" % (name, type(value).__name__))
    if not 0 <= value <= 0xFFFFFFFF:
        raise ValueError("%s must be within 0..4294967295, got %d" % (name, value))
    return value


def _make_trampoline(ref: "weakref.ReferenceType[App]") -> Callable[..., None]:
    """The C callback. It holds the App only weakly: a strong reference would
    form the cycle App -> callback -> App, so an App dropped without `close()`
    would wait for the cycle collector (possibly on another thread, where the
    free is refused and the native handle leaks)."""

    def trampoline(app_ptr: Any, event_ptr: Any, user_data: Any) -> None:
        app = ref()
        if app is not None:
            app._dispatch(event_ptr)

    return trampoline


def _seed_value(seed: Union[int, str]) -> int:
    if isinstance(seed, str):
        match = _HEX_COLOR.match(seed.strip())
        if not match:
            raise ValueError("seed must be #RRGGBB, got %r" % (seed,))
        return int(match.group(1), 16)
    if isinstance(seed, bool) or not isinstance(seed, int):
        raise TypeError("seed must be an int 0xRRGGBB or a #RRGGBB string")
    if not 0 <= seed <= 0xFFFFFF:
        raise ValueError("seed must be within 0x000000..0xFFFFFF")
    return seed


def _variant_value(variant: Union[Variant, int, str]) -> int:
    if isinstance(variant, str):
        try:
            return int(Variant[variant.strip().upper()])
        except KeyError:
            raise ValueError("unknown variant %r" % (variant,))
    if isinstance(variant, bool):
        raise TypeError("variant must be a Variant, a name or an index")
    return int(Variant(variant))


def _contrast_value(contrast: Union[Contrast, int, str]) -> int:
    if isinstance(contrast, str):
        try:
            return int(Contrast[contrast.strip().upper()])
        except KeyError:
            raise ValueError("unknown contrast %r" % (contrast,))
    if isinstance(contrast, bool):
        raise TypeError("contrast must be a Contrast, a name or an index")
    return int(Contrast(contrast))


class App:
    """One declarative Iron window.

    Use as a context manager or call `close()` when done. Values and events
    work before `run()` too (for example in headless checks).
    """

    def __init__(self, title: str = "Iron", width: int = 800, height: int = 600):
        self._h: Optional[int] = None
        self._pending: Optional[BaseException] = None
        self._running = False
        width = _u32("width", width)
        height = _u32("height", height)
        self._lib = _lib.load()
        out = c_void_p()
        status = self._lib.iron_app_new(_enc(title), width, height, byref(out))
        _check(status)
        self._h = out.value
        self._handlers: Dict[str, List[Handler]] = {}
        self._all_handlers: List[Handler] = []
        # Keep the CFUNCTYPE object alive for as long as the App exists.
        self._cb = IronEventCallback(_make_trampoline(weakref.ref(self)))
        self._st(self._lib.iron_app_set_callback(self._h, self._cb, None))

    # -- lifetime ---------------------------------------------------------

    def __enter__(self) -> "App":
        return self

    def __exit__(self, exc_type, exc, tb) -> None:
        self.close()

    def close(self) -> None:
        """Frees the native app. iron_ffi refuses the free from another
        thread (IRON_ERR_THREAD), inside a handler or while `run()` is active
        (IRON_ERR_BUSY): then the App stays open and usable and IronError is
        raised. `iron_app_free` returns void, so the outcome is read from
        `iron_last_status` (and the message from `iron_last_error`)."""
        if self._h is None:
            return
        self._lib.iron_app_free(self._h)
        status = _lib.last_status()
        if status != 0:
            raise IronError(status, _lib.last_error())
        self._h = None

    def __del__(self) -> None:
        # Best effort: a refused free (wrong thread, interpreter shutdown)
        # leaks the native handle instead of raising from a finalizer.
        try:
            self.close()
        except Exception:
            pass

    def _st(self, status: int) -> None:
        """Like `_check`, but first re-raises a KeyboardInterrupt or SystemExit
        that a handler raised (it cannot cross the C frames, so it waits here)."""
        pending, self._pending = self._pending, None
        if pending is not None:
            raise pending
        _check(status)

    def _handle(self) -> int:
        if self._h is None:
            raise RuntimeError("the App is closed")
        return self._h

    # -- screens ----------------------------------------------------------

    def load_json(self, text: str) -> None:
        self._st(self._lib.iron_app_load_json(self._handle(), _enc(text)))

    def load_toml(self, text: str) -> None:
        self._st(self._lib.iron_app_load_toml(self._handle(), _enc(text)))

    def load_file(self, path: Union[str, "os.PathLike[str]"]) -> None:
        """Loads a `.json` or `.toml` file (remembered for hot reload)."""
        self._st(self._lib.iron_app_load_file(self._handle(), _enc(os.fspath(path))))

    def load(self, screen: Dict[str, Any]) -> None:
        """Loads a screen given as a dict (serialized to JSON)."""
        self.load_json(json.dumps(screen, ensure_ascii=False))

    def hot_reload(self, enabled: bool) -> None:
        """In debug builds of the library, `run()` reloads the loaded file on save."""
        self._st(self._lib.iron_app_set_hot_reload(self._handle(), 1 if enabled else 0))

    # -- values -----------------------------------------------------------

    def __getitem__(self, key: str) -> str:
        return self.get_text(key)

    def __setitem__(self, key: str, value: Union[bool, int, float, str]) -> None:
        if isinstance(value, bool):
            self.set_bool(key, value)
        elif isinstance(value, (int, float)):
            self.set_number(key, value)
        elif isinstance(value, str):
            self.set_text(key, value)
        else:
            raise TypeError("state values are bool, number or str, not %s" % type(value).__name__)

    def set_text(self, key: str, value: str) -> None:
        self._st(self._lib.iron_app_set_text(self._handle(), _enc(key), _enc(value)))

    def set_bool(self, key: str, value: bool) -> None:
        self._st(self._lib.iron_app_set_bool(self._handle(), _enc(key), 1 if value else 0))

    def set_number(self, key: str, value: Union[int, float]) -> None:
        self._st(self._lib.iron_app_set_number(self._handle(), _enc(key), c_double(float(value))))

    def get_text(self, key: str) -> str:
        """Any value as text (`"true"`/`"false"`, numbers in shortest form)."""
        return self._read_text(self._lib.iron_app_get_text, _enc(key))

    def get_bool(self, key: str) -> bool:
        out = c_int(0)
        self._st(self._lib.iron_app_get_bool(self._handle(), _enc(key), byref(out)))
        return bool(out.value)

    def get_number(self, key: str) -> float:
        out = c_double(0.0)
        self._st(self._lib.iron_app_get_number(self._handle(), _enc(key), byref(out)))
        return out.value

    def _read_text(self, func: Any, *args: bytes) -> str:
        """Calls a `(app, ...args, buf, cap, out_len)` function, growing the
        buffer once when it reports IRON_ERR_BUFFER (out_len is the needed length)."""
        cap = 256
        while True:
            buf = ctypes.create_string_buffer(cap)
            out_len = c_size_t(0)
            status = func(
                self._handle(), *args, ctypes.cast(buf, c_void_p), cap, byref(out_len)
            )
            if status == IRON_ERR_BUFFER and out_len.value + 1 > cap:
                cap = out_len.value + 1
                continue
            _check(status)
            return buf.value.decode("utf-8", "replace")

    # -- navigation -------------------------------------------------------

    def navigate(self, page: str) -> None:
        self._st(self._lib.iron_app_navigate(self._handle(), _enc(page)))

    @property
    def current_page(self) -> str:
        return self._read_text(self._lib.iron_app_current_page)

    def activate(self, node_id: str) -> None:
        """Presses a button, same path as a pointer or keyboard press."""
        self._st(self._lib.iron_app_activate(self._handle(), _enc(node_id)))

    # -- theme ------------------------------------------------------------

    def set_theme(
        self,
        seed: Union[int, str, None] = None,
        variant: Union[Variant, int, str, None] = None,
        dark: Optional[bool] = None,
        contrast: Union[Contrast, int, str, None] = None,
        preset: Optional[str] = None,
    ) -> None:
        """Changes the given theme fields; `None` leaves a field unchanged.
        Works before or after loading; applied live while running."""
        h = self._handle()
        if seed is not None:
            self._st(self._lib.iron_app_set_theme_seed(h, _seed_value(seed)))
        if variant is not None:
            self._st(self._lib.iron_app_set_theme_variant(h, _variant_value(variant)))
        if dark is not None:
            self._st(self._lib.iron_app_set_dark(h, 1 if dark else 0))
        if contrast is not None:
            self._st(self._lib.iron_app_set_contrast(h, _contrast_value(contrast)))
        if preset is not None:
            self._st(self._lib.iron_app_set_theme_preset(h, _enc(preset)))

    def clear_theme_preset(self) -> None:
        self._st(self._lib.iron_app_set_theme_preset(self._handle(), None))

    # -- events -----------------------------------------------------------

    def on(self, action: str) -> Callable[[Handler], Handler]:
        """Decorator: `@app.on("save")` runs for events whose action is `save`."""

        def register(fn: Handler) -> Handler:
            self._handlers.setdefault(action, []).append(fn)
            return fn

        return register

    def on_event(self, fn: Handler) -> Handler:
        """Decorator: `@app.on_event` runs for every event."""
        self._all_handlers.append(fn)
        return fn

    def _dispatch(self, event_ptr: Any) -> None:
        # Runs inside C: nothing may escape this function. Ordinary errors in
        # a handler are printed and the next handler runs. KeyboardInterrupt
        # and SystemExit are kept, the window is asked to close, and the call
        # that triggered the event raises them once control is back in Python.
        try:
            raw: IronEvent = event_ptr.contents
            try:
                kind = EventKind(raw.kind)
            except ValueError:
                return
            event = Event(
                kind=kind,
                source=_dec(raw.source),
                action=_dec(raw.action),
                value=_dec(raw.value),
            )
            handlers = list(self._all_handlers) + list(self._handlers.get(event.action, ()))
            for handler in handlers:
                try:
                    handler(event)
                except (KeyboardInterrupt, SystemExit) as exc:
                    if self._pending is None:
                        self._pending = exc
                    if self._running and self._h is not None:
                        self._lib.iron_app_request_exit(self._h)
                    return
                except BaseException:
                    traceback.print_exc()
        except BaseException:
            traceback.print_exc(file=sys.stderr)

    # -- run loop ---------------------------------------------------------

    def run(self) -> None:
        """Opens the window and blocks until it closes. Once per process."""
        h = self._handle()
        self._running = True
        try:
            self._st(self._lib.iron_app_run(h))
        finally:
            self._running = False

    def request_exit(self) -> None:
        """Closes the window at the next idle point (call it from a handler)."""
        self._st(self._lib.iron_app_request_exit(self._handle()))
