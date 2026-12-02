"""Example: a declarative form window.

Run from bindings/python (after building iron-ffi, or with IRON_FFI_LIB set):

    python examples/form.py
"""

import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

from iron_py import App  # noqa: E402

SCREEN = {
    "version": 1,
    "title": "Sign up",
    "theme": {"seed": "#6750A4", "variant": "vibrant", "dark": False},
    "state": {"name": "", "agree": False, "volume": 40},
    "start": "home",
    "pages": [
        {
            "id": "home",
            "title": "Home",
            "root": {
                "type": "column",
                "gap": 12,
                "children": [
                    {"type": "text", "text": "Hello, {name}!"},
                    {
                        "type": "text_field",
                        "id": "name",
                        "label": "Name",
                        "bind": "name",
                        "on_submit": "save",
                    },
                    {
                        "type": "switch",
                        "id": "agree",
                        "label": "Agree",
                        "bind": "agree",
                        "on_change": "agree_changed",
                    },
                    {
                        "type": "slider",
                        "id": "volume",
                        "label": "Volume",
                        "bind": "volume",
                        "min": 0,
                        "max": 100,
                        "steps": 10,
                        "on_change": "volume_changed",
                    },
                    {"type": "button", "id": "go", "label": "Save", "on_click": "save"},
                    {
                        "type": "button",
                        "id": "to_settings",
                        "label": "Settings",
                        "on_click": "navigate:settings",
                    },
                ],
            },
        },
        {
            "id": "settings",
            "title": "Settings",
            "root": {
                "type": "column",
                "gap": 12,
                "children": [
                    {"type": "text", "text": "Current volume: {volume}"},
                    {
                        "type": "button",
                        "id": "back",
                        "label": "Back",
                        "on_click": "navigate:home",
                    },
                ],
            },
        },
    ],
}


def main() -> None:
    app = App(title="Sign up", width=480, height=640)
    app.load(SCREEN)
    app.set_theme(dark=True)

    @app.on("save")
    def on_save(event):
        print("save: name=%r agree=%s volume=%s" % (
            app["name"], app.get_bool("agree"), app.get_number("volume")))

    @app.on("agree_changed")
    def on_agree(event):
        print("agree changed to", event.value)

    @app.on("volume_changed")
    def on_volume(event):
        print("volume =", event.value)

    @app.on_event
    def log_all(event):
        if event.kind.name == "NAVIGATE":
            print("page:", event.source)

    with app:
        app.run()


if __name__ == "__main__":
    main()
