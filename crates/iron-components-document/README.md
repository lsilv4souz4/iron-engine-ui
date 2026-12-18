# iron-components-document

Material Design 3 document components of Iron Engine UI. Moved out of `iron-components`; `iron-components` re-exports every module at its old path (`iron_components::widgets::document`, `iron_components::widgets::editor`, `iron_components::widgets::diff_view`, `iron_components::widgets::rich_text`, `iron_components::widgets::text_area`) and every item (`iron_components::widgets::Md3CodeEditor`, …).

- Editing: `Md3DocumentEditor` over `DocumentModel`, `Md3CodeEditor`, `Md3TextArea`.
- Reading: `Md3RichText`, `Md3Markdown`, `Md3MarkdownEditor` (the rich-text model and the Markdown parser live in `iron-text`).
- Comparing: `Md3DiffView` (two texts or a unified patch).

**Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-controls` (buttons, icon and copy buttons, text fields and caret memory, menus, virtual list, text, images), `iron-text` (highlighting and the rich-text model, Markdown), `iron-engine-core` (widget trait, layout, scene, events, text editing, diff, locale) and `md3-icons` (colors, springs and symbols).
