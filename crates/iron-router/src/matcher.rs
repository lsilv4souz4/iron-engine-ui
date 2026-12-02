//! The route matcher: a tree of path segments.
//!
//! At each level a static segment is tried first, then `:param`, then
//! `*rest`; a failed branch backtracks to the next kind. Every tree node
//! sits at one depth and is reached by one path, so a lookup visits each
//! node at most once. Two patterns with the same path shape (the same
//! static texts and the same parameter positions) match the same URLs and
//! are refused when the table is built ([`TableError::Conflict`]); the
//! query part never decides between routes.

use crate::error::{RouteError, TableError};
use crate::params::Params;
use crate::pattern::{Pattern, Segment};
use crate::url::RouteUrl;

#[derive(Debug, Default, Clone)]
struct Node {
    /// Sorted by text, for binary search.
    statics: Vec<(String, Node)>,
    param: Option<Box<Node>>,
    /// The route whose `*rest` starts here.
    rest: Option<usize>,
    /// The route whose path ends here.
    end: Option<usize>,
}

/// A route table: patterns by index, in the order they were added.
#[derive(Debug, Default, Clone)]
pub struct Matcher {
    patterns: Vec<Pattern>,
    root: Node,
}

/// A successful lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteMatch {
    /// Index of the matching pattern (order of [`Matcher::add`]).
    pub index: usize,
    /// The captured parameters, decoded.
    pub params: Params,
}

impl Matcher {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// A table with every pattern of `patterns`, in order.
    pub fn from_patterns<'a>(
        patterns: impl IntoIterator<Item = &'a str>,
    ) -> Result<Self, TableError> {
        let mut matcher = Self::new();
        for pattern in patterns {
            matcher.add(pattern)?;
        }
        Ok(matcher)
    }

    /// Adds a pattern; returns its index.
    pub fn add(&mut self, text: &str) -> Result<usize, TableError> {
        let pattern = Pattern::parse(text).map_err(|error| TableError::Pattern {
            pattern: text.to_owned(),
            error,
        })?;
        let index = self.patterns.len();
        let mut node = &mut self.root;
        let mut is_rest = false;
        for segment in pattern.segments() {
            match segment {
                Segment::Static(text) => {
                    let position = match node
                        .statics
                        .binary_search_by(|(known, _)| known.as_str().cmp(text))
                    {
                        Ok(position) => position,
                        Err(position) => {
                            node.statics
                                .insert(position, (text.clone(), Node::default()));
                            position
                        }
                    };
                    let Some((_, child)) = node.statics.get_mut(position) else {
                        return Err(TableError::Conflict {
                            first: String::new(),
                            second: text.to_owned(),
                        });
                    };
                    node = child;
                }
                Segment::Param(_) => {
                    node = node.param.get_or_insert_with(Box::default);
                }
                Segment::Rest(_) => {
                    is_rest = true;
                    break;
                }
            }
        }
        let slot = if is_rest {
            &mut node.rest
        } else {
            &mut node.end
        };
        if let Some(existing) = *slot {
            let first = self
                .patterns
                .get(existing)
                .map(|p| p.as_str().to_owned())
                .unwrap_or_default();
            return Err(TableError::Conflict {
                first,
                second: text.to_owned(),
            });
        }
        *slot = Some(index);
        self.patterns.push(pattern);
        Ok(index)
    }

    /// The pattern at `index`.
    pub fn pattern(&self, index: usize) -> Option<&Pattern> {
        self.patterns.get(index)
    }

    /// Every pattern, in order.
    pub fn patterns(&self) -> &[Pattern] {
        &self.patterns
    }

    /// Finds the route of `url` and captures its parameters.
    pub fn find(&self, url: &RouteUrl) -> Option<RouteMatch> {
        let mut captures = Vec::new();
        let (index, rest) = walk(&self.root, url.segments(), &mut captures, url.host_first())?;
        let pattern = self.patterns.get(index)?;
        let mut params = Params::new();
        let mut captured = captures.into_iter();
        for segment in pattern.segments() {
            match segment {
                Segment::Param(name) => {
                    params.insert(name, vec![captured.next()?.to_owned()], false);
                }
                Segment::Rest(name) => params.insert(name, rest.to_vec(), true),
                Segment::Static(_) => {}
            }
        }
        for name in pattern.query_names() {
            let values = url
                .query()
                .iter()
                .filter(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
                .collect();
            params.insert(name, values, false);
        }
        Some(RouteMatch { index, params })
    }

    /// Parses `text` and finds its route.
    pub fn find_url(&self, text: &str) -> Result<RouteMatch, RouteError> {
        let url = RouteUrl::parse(text)?;
        self.find(&url).ok_or(RouteError::NotFound)
    }
}

/// Matches `segments` from `node`; returns the route and the `*rest` slice.
/// `host` is true while `segments[0]` is the host of a custom-scheme URL,
/// which is case-insensitive (RFC 3986, 3.2.2): static text matches it
/// without case (an exact match first).
fn walk<'a>(
    node: &Node,
    segments: &'a [String],
    captures: &mut Vec<&'a str>,
    host: bool,
) -> Option<(usize, &'a [String])> {
    let Some((first, tail)) = segments.split_first() else {
        return node
            .end
            .map(|index| (index, segments))
            .or_else(|| node.rest.map(|index| (index, segments)));
    };
    if let Ok(position) = node
        .statics
        .binary_search_by(|(known, _)| known.as_str().cmp(first))
    {
        if let Some((_, child)) = node.statics.get(position) {
            if let Some(found) = walk(child, tail, captures, false) {
                return Some(found);
            }
        }
    }
    if host {
        for (known, child) in &node.statics {
            if known != first && known.eq_ignore_ascii_case(first) {
                if let Some(found) = walk(child, tail, captures, false) {
                    return Some(found);
                }
            }
        }
    }
    if let Some(child) = node.param.as_deref() {
        if !first.is_empty() {
            captures.push(first);
            if let Some(found) = walk(child, tail, captures, false) {
                return Some(found);
            }
            captures.pop();
        }
    }
    node.rest.map(|index| (index, segments))
}
