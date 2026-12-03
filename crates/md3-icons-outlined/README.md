# md3-icons-outlined

**Depends on:** no other workspace crate.

The Material Symbols **Outlined** variable font, split from [`md3-icons`](../md3-icons) so each style is a package of its own. Use it through `md3-icons` (feature `symbols-outlined`), not directly.

- **File:** `assets/Outlined.ttf`, 10,729,540 bytes, axes FILL, GRAD, opsz and wght.
- **Feature `embed`:** puts the font in the binary as `md3_icons_outlined::FONT`. Without it the crate is empty and only carries the file, which `iron icons` reads to build the app's own subset.

## Provenance and license

- **Source:** [google/material-design-icons, revision 49d4db35df873165d6bd6ba09b063c7dafbac2f4](https://github.com/google/material-design-icons/tree/49d4db35df873165d6bd6ba09b063c7dafbac2f4/variablefont).
- **URL:** <https://raw.githubusercontent.com/google/material-design-icons/49d4db35df873165d6bd6ba09b063c7dafbac2f4/variablefont/MaterialSymbolsOutlined%5BFILL,GRAD,opsz,wght%5D.ttf>
- **SHA-256:** `77ff1c20896afc6f1abf7d57fc408234dfd021ab050b63e0442e71d6c9f0d6b8`
- **License:** Apache-2.0, by Google (`LICENSE` in this folder). Distribute that license with the binaries that embed the font.

`crates/md3-icons/assets/material-symbols/provenance.json` records the same data for the three styles, and a test of `md3-icons` checks this file against it.
