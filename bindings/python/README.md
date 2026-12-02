# iron-py

Python bindings (ctypes, no dependencies) for Iron Engine UI, on top of the C ABI
of the `iron-ffi` crate. Needs Python 3.8 or newer.

## 1. Build the library

From the repository root:

```
cargo build -p iron-ffi --release
```

This produces `iron_ffi.dll` (Windows), `libiron_ffi.so` (Linux) or
`libiron_ffi.dylib` (macOS) in `target/release`.

## 2. Locate the library

In order of priority:

1. The `IRON_FFI_LIB` environment variable with the full path of the file.
2. The package folder, `target/release` and `target/debug` under the
   repository root, and `$CARGO_TARGET_DIR/{release,debug}` if the variable exists.
   The current folder is not searched (a foreign DLL there would be loaded).
   On load, the ABI version is checked; a different version raises `AbiMismatch`.

Example:

```
set IRON_FFI_LIB=<repo>\target\release\iron_ffi.dll
```

## 3. Run the examples

From `bindings/python`:

```
python examples/form.py            # opens the window
python examples/headless_check.py  # no window; prints OK
python -m unittest discover -s tests
```

## Basic usage

```python
from iron_py import App

app = App(title="Sign up", width=480, height=640)
app.load({"version": 1, "root": {"type": "button", "id": "go", "label": "Save",
                                  "on_click": "save"},
          "state": {}})

@app.on("save")
def save(event):
    print("clicked", event.action)

app.set_theme(seed="#6750A4", variant="vibrant", dark=True)
with app:
    app.run()
```

State values: `app["nome"] = "Ana"`, `app["volume"] = 40`,
`app["ok"] = True` (bool is checked before int). Reading `app["nome"]`
returns text; use `get_bool` and `get_number` for specific types.

## Important rules

- **Threading:** use `App` only on the thread that created it (the UI thread).
  Calls from other threads return a `THREAD` error.
- **`run()`** blocks until the window closes and can be called only once per
  process.
- Library errors raise `IronError` (with `.status` and `.message`).
- Exceptions inside handlers are printed with `traceback` and do not propagate to
  the native library.
