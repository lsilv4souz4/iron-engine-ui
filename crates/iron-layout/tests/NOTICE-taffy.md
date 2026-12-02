# Grid test cases laid out by Chrome from Taffy's fixtures

The `tests/chrome_grid_*.rs` files are generated from the HTML grid fixtures of Taffy (`test_fixtures/grid/*.html`, https://github.com/DioxusLabs/taffy). The local Chrome lays each fixture out (`tools/chrome-fixtures.mjs`, with Taffy's gentest helper), and `tools/port-chrome-tests.mjs` turns what Chrome computed into Rust tests. The expected numbers are the browser's. Only the fixtures and the helper that reads Chrome's layout were used, as test data and test tooling; no Taffy code is part of iron-layout, and Taffy is not a dependency of it.

Taffy is licensed under the MIT License:

> MIT License
>
> Copyright (c) 2018 Visly Inc.
> Copyright (c) 2026 Taffy Authors
>
> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

## How the tests are used

- Every node starts with the web's defaults, as Taffy's base stylesheet sets them in the fixtures.
- Each fixture becomes four Rust tests: border-box and content-box, each in LTR and RTL.
- Layouts are compared before pixel rounding, with a tolerance of 0.05 px: Chrome works in 1/64 px units and floors distributed space to them.
- Chrome reports an absolute box against its containing block; the engine places every node against its parent, so the port tool converts the expected positions. In RTL the root's own x is not compared (the page places it against the right of the viewport).
- A test that needs a feature the engine does not have yet is marked `#[ignore = "<reason>"]`. A fixture Taffy disables upstream (`x` prefix) whose Chrome result we do not follow is marked `disputed`, with the reason.
- To regenerate: put Taffy's `test_fixtures/grid` and `scripts/gentest` in a folder, run `node crates/iron-layout/tools/chrome-fixtures.mjs <fixtures folder> <json folder>`, then `node crates/iron-layout/tools/port-chrome-tests.mjs <json folder> grid`.
