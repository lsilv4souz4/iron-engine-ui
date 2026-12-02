"""unittest version of examples/headless_check.py.

Skipped when the iron_ffi library cannot be found.
Run from bindings/python:  python -m unittest discover -s tests
"""

import contextlib
import io
import os
import sys
import threading
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

from iron_py import App, EventKind, IronError  # noqa: E402
from iron_py import _lib  # noqa: E402
from iron_py._lib import IRON_ERR_NOT_FOUND, IRON_ERR_TYPE  # noqa: E402

SCREEN = {
    "version": 1,
    "title": "Test",
    "state": {"name": "", "agree": False, "volume": 40},
    "start": "home",
    "pages": [
        {
            "id": "home",
            "title": "Início",
            "root": {
                "type": "column",
                "children": [
                    {"type": "text", "text": "Olá, {name}!"},
                    {"type": "text_field", "id": "name", "label": "Nome", "bind": "name"},
                    {"type": "switch", "id": "agree", "label": "Aceito", "bind": "agree"},
                    {"type": "slider", "id": "volume", "label": "Volume", "bind": "volume",
                     "min": 0, "max": 100},
                    {"type": "button", "id": "go", "label": "Salvar", "on_click": "save"},
                    {"type": "button", "id": "to_settings", "label": "Ajustes",
                     "on_click": "navigate:settings"},
                ],
            },
        },
        {
            "id": "settings",
            "title": "Ajustes",
            "root": {"type": "text", "text": "Volume: {volume}"},
        },
    ],
}


def _library_available():
    try:
        _lib.load()
        return True
    except _lib.LibraryNotFound:
        return False


@unittest.skipUnless(_library_available(), "iron_ffi library not found")
class ApiTest(unittest.TestCase):
    def setUp(self):
        self.app = App(title="test", width=320, height=240)
        self.app.load(SCREEN)

    def tearDown(self):
        self.app.close()

    def test_values_round_trip(self):
        app = self.app
        self.assertEqual(app["name"], "")
        app["name"] = "Ana"
        self.assertEqual(app.get_text("name"), "Ana")
        app["volume"] = 70
        self.assertEqual(app.get_number("volume"), 70.0)
        app["agree"] = True
        self.assertIs(app.get_bool("agree"), True)

    def test_long_text_grows_buffer(self):
        text = "x" * 1000
        self.app["name"] = text
        self.assertEqual(self.app["name"], text)

    def test_activate_runs_handler(self):
        seen = []

        @self.app.on("save")
        def on_save(event):
            seen.append(event)

        self.app.activate("go")
        self.assertEqual(len(seen), 1)
        self.assertEqual(seen[0].kind, EventKind.CLICK)
        self.assertEqual(seen[0].action, "save")

    def test_navigation(self):
        self.assertEqual(self.app.current_page, "home")
        self.app.navigate("settings")
        self.assertEqual(self.app.current_page, "settings")

    def test_errors_raise_iron_error(self):
        with self.assertRaises(IronError) as cm:
            self.app.navigate("nope")
        self.assertEqual(cm.exception.status, IRON_ERR_NOT_FOUND)

        with self.assertRaises(IronError) as cm:
            self.app.activate("missing")
        self.assertEqual(cm.exception.status, IRON_ERR_NOT_FOUND)

        with self.assertRaises(IronError) as cm:
            self.app.set_bool("name", True)
        self.assertEqual(cm.exception.status, IRON_ERR_TYPE)

    def test_invalid_seed_is_rejected_before_native_call(self):
        with self.assertRaises(ValueError):
            self.app.set_theme(seed="#12345")
        with self.assertRaises(ValueError):
            self.app.set_theme(variant="nope")


@unittest.skipUnless(_library_available(), "iron_ffi library not found")
class CallbackReentryTest(unittest.TestCase):
    def setUp(self):
        self.app = App(title="test", width=320, height=240)
        self.app.load(SCREEN)

    def tearDown(self):
        self.app.close()

    def test_nested_activate_is_queued_not_reentered(self):
        app = self.app
        calls = {"n": 0}
        log = []
        seen_names = []
        seen_pages = []

        @app.on("save")
        def on_save(event):
            calls["n"] += 1
            log.append("enter")
            app["name"] = "cb"
            seen_names.append(app["name"])
            seen_pages.append(app.current_page)
            app.navigate("settings")
            if calls["n"] == 1:
                app.activate("go")
            log.append("exit")

        app.activate("go")
        self.assertEqual(calls["n"], 2)
        self.assertEqual(seen_names, ["cb", "cb"])
        self.assertEqual(log, ["enter", "exit", "enter", "exit"])
        self.assertEqual(app.current_page, "settings")

    def test_close_inside_handler_is_refused(self):
        app = self.app
        errors = []

        @app.on("save")
        def on_save(event):
            try:
                app.close()
            except IronError as exc:
                errors.append(exc.status)

        app.activate("go")
        self.assertEqual(errors, [_lib.IRON_ERR_BUSY])
        self.assertIsNotNone(app._h)
        app["name"] = "still"
        self.assertEqual(app["name"], "still")

    def test_raising_handler_is_contained(self):
        app = self.app
        later = []

        @app.on("save")
        def boom(event):
            raise ValueError("boom")

        @app.on_event
        def second(event):
            later.append(event.action)

        with contextlib.redirect_stderr(io.StringIO()):
            app.activate("go")  # must not raise
        self.assertEqual(later, ["save"])

    def test_reload_inside_handler_keeps_state(self):
        app = self.app
        app["name"] = "Ana"
        after = []

        @app.on("save")
        def reload_screen(event):
            app.load(SCREEN)
            after.append(app["name"])

        app.activate("go")
        self.assertEqual(after, ["Ana"])


@unittest.skipUnless(_library_available(), "iron_ffi library not found")
class ErrorPathTest(unittest.TestCase):
    def setUp(self):
        self.app = App(title="test", width=320, height=240)
        self.app.load(SCREEN)

    def tearDown(self):
        self.app.close()

    def test_other_thread_get_text_is_refused(self):
        result = {}

        def worker():
            try:
                self.app.get_text("name")
            except IronError as exc:
                result["status"] = exc.status

        t = threading.Thread(target=worker)
        t.start()
        t.join()
        self.assertEqual(result.get("status"), _lib.IRON_ERR_THREAD)

    def test_close_from_other_thread_is_refused(self):
        result = {}

        def worker():
            try:
                self.app.close()
            except IronError as exc:
                result["status"] = exc.status

        t = threading.Thread(target=worker)
        t.start()
        t.join()
        self.assertEqual(result.get("status"), _lib.IRON_ERR_THREAD)
        self.app["name"] = "ok"
        self.assertEqual(self.app["name"], "ok")

    def test_no_screen(self):
        app = App(title="bare", width=320, height=240)
        try:
            with self.assertRaises(IronError) as cm:
                app.set_text("name", "x")
            self.assertEqual(cm.exception.status, _lib.IRON_ERR_NO_SCREEN)
        finally:
            app.close()

    def test_parse_error(self):
        with self.assertRaises(IronError) as cm:
            self.app.load_json("{")
        self.assertEqual(cm.exception.status, _lib.IRON_ERR_PARSE)

    def test_schema_error(self):
        with self.assertRaises(IronError) as cm:
            self.app.load({"version": 1})
        self.assertEqual(cm.exception.status, _lib.IRON_ERR_SCHEMA)

    def test_layout_fields_load(self):
        # The screen's layout fields go through the C ABI.
        self.app.load({
            "version": 1,
            "root": {
                "type": "row", "width": "50%", "grow": 1,
                "padding": {"start": 16, "vertical": 8},
                "children": [
                    {"type": "text", "text": "a", "align_self": "center"},
                    {"type": "column", "position": "absolute",
                     "inset": {"top": 0, "end": 0}, "aspect_ratio": 1},
                ],
            },
        })
        with self.assertRaises(IronError) as cm:
            self.app.load({"version": 1, "root": {"type": "row", "wrap": "sometimes"}})
        self.assertEqual(cm.exception.status, _lib.IRON_ERR_SCHEMA)

    def test_io_error(self):
        with self.assertRaises(IronError) as cm:
            self.app.load_file("does/not/exist.json")
        self.assertEqual(cm.exception.status, _lib.IRON_ERR_IO)

    def test_type_and_not_found(self):
        with self.assertRaises(IronError) as cm:
            self.app.get_number("agree")
        self.assertEqual(cm.exception.status, _lib.IRON_ERR_TYPE)
        with self.assertRaises(IronError) as cm:
            self.app.get_text("undeclared_key")
        self.assertEqual(cm.exception.status, _lib.IRON_ERR_NOT_FOUND)

    def test_request_exit_when_not_running(self):
        with self.assertRaises(IronError) as cm:
            self.app.request_exit()
        self.assertEqual(cm.exception.status, _lib.IRON_ERR_RUNTIME)

    def test_unknown_theme_preset(self):
        with self.assertRaises(IronError) as cm:
            self.app.set_theme(preset="no-such")
        self.assertEqual(cm.exception.status, _lib.IRON_ERR_NOT_FOUND)

    def test_nul_in_string_is_value_error(self):
        with self.assertRaises(ValueError):
            self.app["name"] = "a\0b"

    def test_invalid_utf8_from_raw_call(self):
        status = _lib.load().iron_app_set_text(self.app._h, b"name", b"\xff")
        self.assertEqual(status, _lib.IRON_ERR_UTF8)
        self.assertEqual(status, 2)
        self.assertIn("utf-8", _lib.last_error().lower())
        self.app["name"] = "fine"
        self.assertEqual(self.app["name"], "fine")

    def test_last_error_cleared_by_success(self):
        with self.assertRaises(IronError):
            self.app.navigate("nope")
        self.assertNotEqual(_lib.last_error(), "")
        self.app["name"] = "x"
        self.assertEqual(_lib.last_error(), "")

    def test_methods_after_close(self):
        self.app.close()
        self.app.close()  # second close is a no-op
        with self.assertRaises(RuntimeError):
            self.app.get_text("name")
        with self.assertRaises(RuntimeError):
            self.app.set_text("name", "x")
        with self.assertRaises(RuntimeError):
            _ = self.app.current_page

    def test_zero_width_is_invalid(self):
        with self.assertRaises(IronError) as cm:
            App(title="zero", width=0, height=240)
        self.assertEqual(cm.exception.status, _lib.IRON_ERR_INVALID)


class LoaderTest(unittest.TestCase):
    """R64-15 (F3, F4): the loader checks what it loads and where it looks."""

    def setUp(self):
        self._saved = _lib._lib
        self._env = {k: os.environ.get(k) for k in _lib.ENV_VARS}

    def tearDown(self):
        _lib._lib = self._saved
        for key, value in self._env.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value

    def test_library_without_the_symbols_gives_a_clear_error(self):
        if sys.platform != "win32":
            self.skipTest("needs a system DLL path; Windows only")
        other = os.path.join(os.environ["SystemRoot"], "System32", "kernel32.dll")
        os.environ[_lib.ENV_VAR] = other
        _lib._lib = None
        with self.assertRaises(_lib.AbiMismatch) as cm:
            _lib.load()
        self.assertIn("iron_abi_version", str(cm.exception))

    @unittest.skipUnless(_library_available(), "iron_ffi library not found")
    def test_other_abi_version_is_refused_with_both_versions(self):
        saved = _lib.EXPECTED_ABI_VERSION
        _lib.EXPECTED_ABI_VERSION = 99
        _lib._lib = None
        try:
            with self.assertRaises(_lib.AbiMismatch) as cm:
                _lib.load()
        finally:
            _lib.EXPECTED_ABI_VERSION = saved
        self.assertIn("99", str(cm.exception))
        self.assertIn("1", str(cm.exception))

    def test_current_directory_is_not_searched(self):
        self.assertNotIn(os.getcwd(), _lib._search_dirs())
        self.assertNotIn(os.path.abspath("."), _lib._search_dirs())


@unittest.skipUnless(_library_available(), "iron_ffi library not found")
class BindingsFixesTest(unittest.TestCase):
    """R64-15 (F8, F9, F10, F11)."""

    def test_close_status_is_read_from_the_library_not_from_the_text(self):
        from unittest import mock

        app = App(title="status", width=320, height=240)

        class Stub:
            def iron_app_free(self, handle):
                pass

        real = app._lib
        app._lib = Stub()
        # A message that mentions "thread" must not turn PANIC into THREAD.
        with mock.patch.object(_lib, "last_error", return_value="panic in thread pool"):
            with mock.patch.object(_lib, "last_status", return_value=_lib.IRON_ERR_PANIC):
                with self.assertRaises(IronError) as cm:
                    app.close()
        self.assertEqual(cm.exception.status, _lib.IRON_ERR_PANIC)
        app._lib = real
        app.close()

    def test_keyboard_interrupt_in_a_handler_reaches_the_caller(self):
        app = App(title="kbd", width=320, height=240)
        app.load(SCREEN)
        later = []

        @app.on("save")
        def boom(event):
            raise KeyboardInterrupt

        @app.on_event
        def other(event):
            later.append(event.action)

        with contextlib.redirect_stderr(io.StringIO()) as err:
            with self.assertRaises(KeyboardInterrupt):
                app.activate("go")
        self.assertEqual(err.getvalue(), "", "must not be printed and swallowed")
        # The app is still usable afterwards.
        app["name"] = "ok"
        self.assertEqual(app["name"], "ok")
        app.close()

    def test_system_exit_in_a_handler_reaches_the_caller(self):
        app = App(title="exit", width=320, height=240)
        app.load(SCREEN)

        @app.on("save")
        def leave(event):
            raise SystemExit(3)

        with self.assertRaises(SystemExit) as cm:
            app.activate("go")
        self.assertEqual(cm.exception.code, 3)
        app.close()

    def test_dropping_an_app_frees_it_without_the_garbage_collector(self):
        import gc
        import weakref

        gc.disable()
        try:
            app = App(title="drop", width=320, height=240)
            ref = weakref.ref(app)
            del app
            self.assertIsNone(ref(), "App must not be kept alive by its own callback")
        finally:
            gc.enable()
            gc.collect()

    def test_size_outside_c_uint32_is_a_value_error(self):
        for bad in (2**32 + 320, -1):
            with self.assertRaises(ValueError):
                App(title="big", width=bad, height=240)
            with self.assertRaises(ValueError):
                App(title="big", width=320, height=bad)
        with self.assertRaises(TypeError):
            App(title="float", width=320.5, height=240)


if __name__ == "__main__":
    unittest.main()
