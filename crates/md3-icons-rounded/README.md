# md3-icons-rounded

**Depends on:** no other workspace crate.

The Material Symbols **Rounded** variable font, split from [`md3-icons`](../md3-icons) so each style is a package of its own. Use it through `md3-icons` (feature `symbols-rounded`), not directly.

- **File:** `assets/Rounded.ttf`, 15,213,604 bytes, axes FILL, GRAD, opsz and wght.
- **Feature `embed`:** puts the font in the binary as `md3_icons_rounded::FONT`. Without it the crate is empty and only carries the file, which `iron icons` reads to build the app's own subset.

## Provenance and license

- **Source:** [google/material-design-icons, revision 49d4db35df873165d6bd6ba09b063c7dafbac2f4](https://github.com/google/material-design-icons/tree/49d4db35df873165d6bd6ba09b063c7dafbac2f4/variablefont).
- **URL:** <https://raw.githubusercontent.com/google/material-design-icons/49d4db35df873165d6bd6ba09b063c7dafbac2f4/variablefont/MaterialSymbolsRounded%5BFILL,GRAD,opsz,wght%5D.ttf>
- **SHA-256:** `32e4011709e055596eb8d2dd0f7cb547b47c1d40ac9ecb8fad54f7f7eac202e7`
- **License:** Apache-2.0, by Google (`LICENSE` in this folder). Distribute that license with the binaries that embed the font.

`crates/md3-icons/assets/material-symbols/provenance.json` records the same data for the three styles, and a test of `md3-icons` checks this file against it.
