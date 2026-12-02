//! The diff model: the input (two texts or a patch), the compared document
//! (`DiffDoc`, with per-side syntax tokens) and the comparison itself.
//! Split out of `diff_view.rs`; every public item keeps its
//! `iron_components::widgets::diff_view` path.

use super::*;

/// What the view compares.
pub(super) enum Source {
    Texts(Prop<String>, Prop<String>),
    Patch(Prop<String>),
}

/// Owned copy of the inputs, sent to the worker.
#[derive(Clone, PartialEq)]
pub(super) enum Input {
    Texts(String, String),
    Patch(String),
}

impl Input {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Texts(a, b) => a.len() + b.len(),
            Self::Patch(p) => p.len(),
        }
    }

    fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        match self {
            Self::Texts(a, b) => (0u8, a, b).hash(&mut hasher),
            Self::Patch(p) => (1u8, p).hash(&mut hasher),
        }
        hasher.finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HeaderKind {
    File,
    Hunk,
}

/// A file or hunk title shown before line `at`.
#[derive(Debug, Clone)]
pub(super) struct Header {
    pub(super) at: usize,
    pub(super) kind: HeaderKind,
    pub(super) text: String,
}

/// The computed comparison (built on a worker for large inputs).
#[derive(Debug, Default)]
pub(super) struct DiffDoc {
    pub(super) lines: Vec<DiffLine>,
    /// Syntax tokens per line (empty without a language).
    pub(super) tokens: Vec<Vec<Token>>,
    pub(super) headers: Vec<Header>,
    pub(super) error: Option<PatchError>,
    pub(super) fingerprint: u64,
}

/// Tokens of `lines`, each side with its own line state: deleted lines
/// continue the old text, inserted lines the new one. `states` carries the
/// two states from one call to the next (the hunks of a file), so a hunk that
/// starts inside a comment or string keeps its highlight; `None` starts both
/// sides from the initial state.
fn tokenize_sides(
    lines: &[DiffLine],
    hl: &dyn Highlighter,
    out: &mut Vec<Vec<Token>>,
    states: &mut Option<(iron_text::syntax::LineState, iron_text::syntax::LineState)>,
) {
    let (mut old_state, mut new_state) =
        states.unwrap_or_else(|| (hl.initial_state(), hl.initial_state()));
    let mut scratch = Vec::new();
    for line in lines {
        let mut tokens = Vec::new();
        match line.kind {
            DiffKind::Delete => old_state = hl.tokenize_line(&line.text, old_state, &mut tokens),
            DiffKind::Insert => new_state = hl.tokenize_line(&line.text, new_state, &mut tokens),
            DiffKind::Equal => {
                new_state = hl.tokenize_line(&line.text, new_state, &mut tokens);
                scratch.clear();
                old_state = hl.tokenize_line(&line.text, old_state, &mut scratch);
            }
        }
        out.push(tokens);
    }
    *states = Some((old_state, new_state));
}

/// Compares the input (pure: runs on the worker or inline).
pub(super) fn compute(input: Input, language: Option<Language>, endings: LineEndings) -> DiffDoc {
    compute_until(input, language, endings, || false).unwrap_or_default()
}

/// [`compute`] that gives up between stages (after the line diff, between
/// files and hunks of a patch) once `stop` says so: the worker's result is
/// no longer wanted.
pub(super) fn compute_until(
    input: Input,
    language: Option<Language>,
    endings: LineEndings,
    stop: impl Fn() -> bool,
) -> Option<DiffDoc> {
    let fingerprint = input.fingerprint();
    let mut doc = DiffDoc {
        fingerprint,
        ..DiffDoc::default()
    };
    match input {
        Input::Texts(old, new) => {
            doc.lines = diff_lines_with(&old, &new, endings);
            if stop() {
                return None;
            }
            if let Some(language) = &language {
                tokenize_sides(
                    &doc.lines,
                    language.highlighter(),
                    &mut doc.tokens,
                    &mut None,
                );
            }
        }
        Input::Patch(patch) => match parse_unified_patch(&patch) {
            Ok(files) => {
                for file in files {
                    if stop() {
                        return None;
                    }
                    let file_language = language.clone().or_else(|| {
                        let ext = file.path()?.rsplit_once('.')?.1.to_owned();
                        let language = Language::from_extension(&ext);
                        (language != Language::PlainText).then_some(language)
                    });
                    if let Some(path) = file.path() {
                        doc.headers.push(Header {
                            at: doc.lines.len(),
                            kind: HeaderKind::File,
                            text: path.to_owned(),
                        });
                    }
                    // The states run on through the file's hunks, not per hunk.
                    let mut sides = None;
                    for hunk in file.hunks {
                        doc.headers.push(Header {
                            at: doc.lines.len(),
                            kind: HeaderKind::Hunk,
                            text: hunk.header(),
                        });
                        match &file_language {
                            Some(language) => tokenize_sides(
                                &hunk.lines,
                                language.highlighter(),
                                &mut doc.tokens,
                                &mut sides,
                            ),
                            None => doc.tokens.extend(hunk.lines.iter().map(|_| Vec::new())),
                        }
                        doc.lines.extend(hunk.lines);
                    }
                }
            }
            Err(error) => doc.error = Some(error),
        },
    }
    Some(doc)
}
