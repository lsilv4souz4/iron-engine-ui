# Fuzzing (cargo-fuzz)

libFuzzer targets for the in-house decoders and the SVG parser of
`iron-engine-core`. This directory is a standalone package with its own
`[workspace]`, so the repository's `cargo build` / `cargo test` never touch
it, and `libfuzzer-sys` is never a dependency of product code.

| Target        | Entry point                                  |
|---------------|----------------------------------------------|
| `jpeg_decode` | `iron_engine_core::image::decode_jpeg`              |
| `webp_decode` | `iron_engine_core::image::decode_webp` (+ header probe) |
| `svg_parse`   | `iron_engine_core::svg::parse_svg_bytes` + `to_scene` |
| `layout_tree` | `iron_layout::LayoutTree`: a generated tree and changes to it; incremental layout must equal a layout from scratch |
| `png_decode` | `iron_engine_core::image::decode_png` |
| `zlib_inflate` | `iron_engine_core::archive::zlib_decompress` |
| `zip_entries` | `iron_engine_core::archive::stored_entries_with` |
| `font_load` | `iron_engine_core::text::atlas::GlyphAtlas` with an embedded font |
| `html_import` | `iron_text::RichText::from_html` + `to_html` |
| `markdown` | `iron_text::RichText::from_markdown`, `markdown_to_html`, `commonmark_to_html` |
| `json_parse` | `iron_engine_ui::declarative::json::Json::parse` |
| `toml_parse` | `iron_engine_ui::declarative::toml::parse` |

## Running

cargo-fuzz needs a nightly toolchain (sanitizers):

```sh
rustup toolchain install nightly
cargo install cargo-fuzz
cd fuzz
cargo +nightly fuzz run webp_decode -- -max_total_time=600
cargo +nightly fuzz run jpeg_decode -- -max_len=200000
cargo +nightly fuzz run svg_parse   -- -max_len=65536
cargo +nightly fuzz run layout_tree -- -max_len=512
```

On Windows (MSVC), the fuzz binaries link the AddressSanitizer runtime
dynamically. Put the MSVC folder that holds `clang_rt.asan_dynamic-x86_64.dll`
on `PATH` first, or the binary exits at once with `STATUS_DLL_NOT_FOUND`
(`0xc0000135`), for example:

```sh
export PATH="/c/Program Files (x86)/Microsoft Visual Studio/2022/BuildTools/VC/Tools/MSVC/<version>/bin/Hostx64/x64:$PATH"
```

A panic aborts the process on Windows before libFuzzer can save the input, so
`artifacts/` may stay empty: run with `RUST_BACKTRACE=1` and read the panic
location from the output.

Every parser of outside input has a target, and
`fuzz/seeds/<target>/` keeps a few seeds in the repository (among them archives
that declare gigabytes); `corpus/` is ignored by git, so copy the
seeds in first. `crates/iron-engine-ui/tests/fuzz_coverage.rs` fails when a
parser has no target or no seeds, and runs the seeds through the parsers in
every `cargo test`:

```sh
for t in seeds/*; do mkdir -p corpus/${t#seeds/}; cp $t/* corpus/${t#seeds/}/; done
```

First run (60 s each, no failure): png_decode 5.7 M inputs,
zlib_inflate 605 k, zip_entries 1.3 M, font_load 488 k, html_import 74 k,
markdown 20 k (the slowest: about 3 ms an input of up to 64 KB), json_parse
2.1 M, toml_parse 893 k.

A good starting corpus is the conformance fixtures:

```sh
mkdir -p corpus/webp_decode corpus/jpeg_decode
cp ../crates/iron-engine-core/tests/data/webp/*.webp corpus/webp_decode/
cp ../crates/iron-engine-core/tests/data/jpeg/*.jpg  corpus/jpeg_decode/
```

Crashes land in `artifacts/<target>/`; replay one with
`cargo +nightly fuzz run <target> artifacts/<target>/<file>`, then add the
input as a regression test next to the decoder.

On stable Rust, `crates/iron-engine-core/tests/image_fuzz.rs` runs a deterministic
mutation fuzzer over the same decoders (thousands of cases in every
`cargo test`, many more with
`cargo test -p iron-engine-core --features image-png --release --test image_fuzz -- --ignored`).
