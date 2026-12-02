# Origem dos casos de teste da especificação

These files are third-party test data, used only by `tests/spec_conformance.rs`.
They are read as text and never executed.

| File | Source URL | Version | Downloaded | Size (bytes) | SHA-256 |
|---|---|---|---|---|---|
| `spec.json` | https://spec.commonmark.org/0.31.2/spec.json | CommonMark 0.31.2 | 2026-11-16 | 140487 | `d431b29d97b6f73e69d547109cf5081578fac931e72afe95639ebe766c1b2a20` |
| `gfm-spec.txt` | https://raw.githubusercontent.com/github/cmark-gfm/master/test/spec.txt | cmark-gfm, branch `master` (no tag or commit pinned) | 2026-11-16 | 216680 | `7d8e5814befec287ac116786d81ff14e0adc9b13295b4494649e995408fd871c` |

Licence: CC BY-SA 4.0 (Creative Commons Attribution-ShareAlike 4.0 International).
The derived file `examples.tsv` is the same content in another layout, so it
carries the same licence. The conversion is done by `convert.py`.

## Derived files

- `examples.tsv`, made by `convert.py` from the two files above. Generated; do
  not edit it by hand. Regenerate with, from the repository root:
  `uv run --no-project python -I crates/iron-text/tests/spec/convert.py`
- `convert.py`, the conversion script.
- `known_failures.txt`, the list of examples that are allowed to fail. It is
  maintained by hand; the test checks it against the real results.

## Which examples are used

- CommonMark: all 652 examples of `spec.json` (suite `cm`).
- GFM: only the extension examples of `gfm-spec.txt`, the fence tags `table`,
  `strikethrough`, `autolink` and `tagfilter` (22 examples, suite `gfm`).
  The plain examples in that file repeat CommonMark from an older version and
  are not used. The `disabled` examples need the extension off and are not used.
- The number of a GFM example is its position among all 672 examples in
  `gfm-spec.txt`, so it stays the same when the file is updated.
