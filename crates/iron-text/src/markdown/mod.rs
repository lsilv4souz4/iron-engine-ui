//! Own Markdown: CommonMark 0.31 (blocks and inlines) with the GFM extensions
//! for tables, strikethrough (`~~`) and task lists.
//!
//! Two phases, as in the CommonMark reference algorithm:
//!
//! 1. **Blocks** — line by line, with the stack of open containers
//!    (quotes, lists, items) and leaves (paragraph, heading, code, rule,
//!    table). Each line first tries to continue the open containers,
//!    then to open new blocks; the rest becomes text (with lazy
//!    paragraph continuation). Link definitions are read when closing
//!    paragraphs.
//! 2. **Inlines** — scan of the text of each leaf, with the stack of
//!    delimiters (`*`, `_`, `~`) and of brackets (links and images), over the
//!    arena tree with linked lists.
//!
//! Raw HTML (block and inline) is read by the HTML mode of the content policy:
//! as text, filtered by the policy, or as it came. Nothing here panics
//! or recurses without bound: the depth of containers and of inlines
//! is limited.

mod ast;
mod autolink;
mod block;
mod embedded;
pub(crate) mod entities;
mod export;
mod html;
mod inline;
mod memo;
mod raw;
mod rich;
#[cfg(test)]
mod tests;

pub(crate) use export::export;
pub use html::{
    commonmark_to_html, commonmark_to_html_with_policy, markdown_to_html,
    markdown_to_html_with_policy,
};
pub use memo::{
    to_rich_text_reusing, to_rich_text_reusing_with_policy, update_rich_text_reusing_with_policy,
    ParseMemo,
};
pub use rich::code_block_with_text;
pub(crate) use rich::{code_block, to_rich_text, to_rich_text_with_policy};

use crate::ContentPolicy;
use ast::*;
use autolink::autolink_blocks;
use block::*;
use embedded::*;
use entities::*;
use html::*;
use inline::*;
use memo::{memo_code, memo_inlines};
use raw::*;

/// Maximum nesting depth of blocks (quotes/lists).
const MAX_DEPTH: usize = 64;
