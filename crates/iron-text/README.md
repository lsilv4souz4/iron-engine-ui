# iron-text

Rich-text model of Iron Engine UI, without widgets. Moved out of `iron-components`. The widgets (`Md3RichText`, `Md3Markdown`, `Md3MarkdownEditor`) stay in `iron-components-document`, in its `rich_text` module, which re-exports this crate's model; `iron_components::widgets::rich_text` keeps the old path to that module.

- `RichText`, `Block`, `BlockKind`, `Span`, `SpanStyle`, `ColorRole`, `CodeLang`, `CellAlign`, `MarkdownAlert`, `RichPos`: the document model.
- `RichText::from_html` / `to_html`: import and export of an HTML subset, with an own tolerant parser that never executes anything.
- `RichText::from_markdown` / `to_markdown` and `markdown_to_html`: own CommonMark 0.31 parser with the GFM extensions (tables, strikethrough, task lists, alerts).
- `MarkdownCommand` and `apply_markdown_command`: pure text transformations for a Markdown editor toolbar.

## Embedded HTML in Markdown (`ContentPolicy`)

HTML inside Markdown (the seven HTML block start/end conditions and the raw inline HTML of CommonMark 0.31.2) is read according to `ContentPolicy::html_mode()` (`HtmlMode`):

- `Sanitized` (**the default**): read with the crate's own HTML reader and filtered by the policy. Allowed by default: formatting, headings, paragraphs, lists, tables, quotes, code, rule, break, links, image, `details`/`summary`, `sub`/`sup`, `kbd`, `mark`, `del`/`ins`, `span`/`div` (no style). Never allowed by default: `script`, `style`, `iframe`, `object`, `embed`, `form` and form fields, `link`, `meta`, `base`, event attributes (`on*`), `style`, `srcdoc`, and any URL outside the link rule (`href`, `src` and the other URL attributes). Nothing is loaded by the library. What is filtered disappears without leaving executable code; the text inside a filtered element stays, except the content of `script` and `style`.
- `Text`: HTML is plain text (a paragraph of escaped text in `markdown_to_html`, raw source in rich text).
- `Raw`: passed on as written in `markdown_to_html` (what the CommonMark specification asks for; only for trusted sources). In rich text every element and attribute is read, but the link rule and the removal of `script`/`style` still apply.

The app changes each rule with `with_html_mode`, `allow_html_element` / `with_html_elements` / `deny_html_element`, `allow_html_attribute` / `with_html_attributes` / `deny_html_attribute` and the existing link methods (`allow_link_scheme`, ...), and passes the policy to `RichText::from_markdown_with_policy` or `markdown_to_html_with_policy`.

**Behavior change:** with the default policy, HTML in Markdown is now interpreted. Results that change by default: `RichText::from_markdown`, `RichText::from_markdown_with_policy` (with a default-built policy), `markdown_to_html`, `markdown_to_html_with_policy` (same), and the hidden `commonmark_to_html*`. `to_rich_text_reusing` (the editor's incremental parse) deliberately stays in `Text` mode so that the editor writes HTML back unchanged. `RichText::from_html` is unchanged. Comments, instructions and declarations stay raw blocks in rich text.

**Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), and `iron-engine-core` (localized alert titles).

## Syntax highlighting (`iron_text::syntax`)

Incremental syntax highlighting, one line at a time, with no third-party crates (formerly the crate `iron-syntax`; `iron_components::widgets::syntax` re-exports it at the old path).

- `Highlighter`: tokenizes one line from an opaque `LineState`; custom languages implement it and enter through `Language::Custom`.
- `SyntaxCache`: tokens and states per line; an edit re-tokenizes only until the state converges.
- `SyntaxPalette`: the color of each `TokenKind`, from the theme's color roles.

Built-in: 20 languages, each with its own highlighter: Rust, JSON, TOML, Markdown, JavaScript/TypeScript, Python, SQL, HTML/XML, CSS, C, C++, C#, Java, Go, Kotlin, Swift, PHP, Bash and YAML. Plain text is also available, with no highlighter of its own.
