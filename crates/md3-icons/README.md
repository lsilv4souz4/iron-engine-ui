# md3-icons

**Depends on:** `md3-icons-outlined`, `md3-icons-rounded` and `md3-icons-sharp` (the full font of each style, embedded only by its `symbols-*` feature).

Official Google Material Symbols catalog, embedded for native Rust applications. Imported snapshot: **4,301 names, 4,001 distinct codepoints**, in the **Outlined, Rounded and Sharp** families. Some names are aliases of the same glyph; the cache deduplicates them by codepoint.

Pinned source: [google/material-design-icons, revision 49d4db35df873165d6bd6ba09b063c7dafbac2f4](https://github.com/google/material-design-icons/tree/49d4db35df873165d6bd6ba09b063c7dafbac2f4/variablefont). Usage reference: [Material Symbols guide](https://developers.google.com/fonts/docs/material_symbols).

## Public use

```rust
use iron_engine_ui::prelude::*;

if let Some(symbol) = find_symbol("home") {
    let icon = Md3Icon::from_symbol(symbol)
        .with_symbol_style(MaterialSymbolStyle::Rounded)
        .with_size(32.0);
}
```

`MATERIAL_SYMBOLS` is a sorted static table; `find_symbol` uses binary search, without building a map or allocating strings at runtime. The existing SVG constants in `Md3IconPaths` remain available.

## Storage and rendering

- The three original TTF fonts live in their own packages (`md3-icons-outlined`, `md3-icons-rounded`, `md3-icons-sharp`: one package cannot pass 10 MB on crates.io) and are embedded with `include_bytes!`. There is no need to install fonts, access the network or read thousands of SVGs when the application runs.
- TTF is the choice of this implementation because the Swash rasterizer consumes that format directly. WOFF2 would need an extra decoding step; fixed bitmaps would need per-size variants. The decision is specific to the current backend.
- The font is vector; Swash rasterizes masks with antialiasing. The UI R8 atlas stores the result per family, codepoint and size. Color and position reuse the same mask.
- The atlas has a limited size and recycles the caches between scenes, before the base pass. It is not invalidated between the base/overlay passes.
- The gallery mounts at most 24 tiles per page. Search uses the metadata; it does not rasterize the whole collection to produce results.
- Trade-off: the three fonts total **34,846,716 bytes**, which increases the binary. No FPS improvement is claimed without measurement. The FILL/GRAD/opsz/wght axes stay at the fonts' default values; the per-app subset (section below) is what reduces the binary.

## Per-app font subset

An app can replace the full font with a subset generated with only the icons it uses. `MaterialSymbolStyle::register_font` registers the subset font, which takes priority over the embedded one. Registration must happen before the first frame: if text is already using the embedded font of that style, the call returns `RegisterFontError::AlreadyInUse`, instead of succeeding with no effect; `builtin_font_data` returns the embedded font of a style; `ENGINE_SYMBOLS` lists the icons that the engine's own components draw. The `subsetter` feature (module `md3_icons::subset`) generates the subset and is used by the `iron icons` command.

## Provenance and license

The fonts are optional by feature: `symbols-outlined`, `symbols-rounded`, `symbols-sharp` (all **off** by default; turn on the ones you use). An SVG consumer can use `default-features = false`. `MaterialSymbolStyle::is_available` and `try_font_data` expose the compiled capability; `font_data` returns an empty slice for disabled families. The name catalog remains available for search/metadata.

`assets/material-symbols/provenance.json` records the revision, URLs, sizes and SHA-256 (the `.ttf` files it lists are in `md3-icons-<style>/assets`, each with its own copy of the license). The `.codepoints` maps are kept for checking; `src/symbols.rs` is the Rust table derived from them. `assets/material-symbols/LICENSE` preserves the Apache 2.0 license of the source project. Distribute that license with the assets/binaries that embed them.

Reproducible update, from the workspace root:

```powershell
node crates/md3-icons/tools/import-material-symbols.mjs --revision 49d4db35df873165d6bd6ba09b063c7dafbac2f4
```

The tests check ordering/search, count, order and `.codepoints` maps of the catalog, engine names in the catalog, the presence of each codepoint in the `cmap` of the three fonts (with the `subsetter` feature), typed draw commands, cache and pagination of the whole collection without exhausting the atlas.
