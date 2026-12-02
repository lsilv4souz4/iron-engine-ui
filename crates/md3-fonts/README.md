# md3-fonts

Embedded UI text fonts for Iron Engine UI: Geist Sans (feature `geist`) and Roboto (feature `roboto`), both variable and under the SIL Open Font License 1.1. Origin and SHA-256 of each file are in `assets/*/provenance.json`.

**Depends on:** no other workspace crate.

The bundled Roboto reports version 3.015 in the `name` table of its TTF (checked by `tests/provenance.rs`). Tests also require every `url` in `provenance.json` to point at the recorded `revision`, never at a branch.
