"""Headless check: exercises the API without opening a window.

Intended for CI when Python and the iron_ffi library are available:

    python examples/headless_check.py
"""

import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

from iron_py import App, EventKind, IronError  # noqa: E402
from iron_py._lib import IRON_ERR_NOT_FOUND, IRON_ERR_TYPE  # noqa: E402

SCREEN = {
    "version": 1,
    "title": "Check",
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


def expect_error(status, fn):
    try:
        fn()
    except IronError as err:
        assert err.status == status, "status %s, expected %s" % (err.status, status)
        return
    raise AssertionError("expected IronError with status %s" % status)


def main() -> None:
    app = App(title="check", width=320, height=240)
    try:
        app.load(SCREEN)

        assert app["name"] == ""
        app["name"] = "Ana"
        assert app["name"] == "Ana"
        assert app.get_text("name") == "Ana"

        app["volume"] = 70
        assert app.get_number("volume") == 70.0

        app["agree"] = True
        assert app.get_bool("agree") is True
        assert app["agree"] == "true"

        assert app.current_page == "home"

        seen = []

        @app.on("save")
        def on_save(event):
            seen.append(event)

        app.activate("go")
        assert len(seen) == 1, "save handler did not run"
        assert seen[0].kind == EventKind.CLICK
        assert seen[0].action == "save"

        app.navigate("settings")
        assert app.current_page == "settings"

        expect_error(IRON_ERR_NOT_FOUND, lambda: app.navigate("nope"))
        expect_error(IRON_ERR_NOT_FOUND, lambda: app.activate("missing"))
        expect_error(IRON_ERR_NOT_FOUND, lambda: app.get_text("undeclared"))
        expect_error(IRON_ERR_TYPE, lambda: app.set_bool("name", True))
    finally:
        app.close()
    print("OK")


if __name__ == "__main__":
    main()
