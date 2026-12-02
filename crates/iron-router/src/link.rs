//! Link aliases: another shape of link for a route, declared once.
//!
//! An app's links outlive its routes: an old link (`app://page/<id>`) or a
//! short one (`/p`) keeps opening the right screen when an alias rewrites
//! it to a route URL before the route reads it. Routes win: an alias only
//! applies to a URL no route reads.

use crate::error::TableError;
use crate::matcher::Matcher;
use crate::pattern::{Pattern, RoutePatternError, Segment};
use crate::url::RouteUrl;

/// Link shapes rewritten to route URLs (see the module docs).
///
/// ```
/// use iron_router::{LinkAliases, RouteUrl};
///
/// let aliases = LinkAliases::new().alias("/page/:id", "/:id")?;
/// let url = RouteUrl::parse("app://page/menus?tab=code")?;
/// assert_eq!(aliases.rewrite(&url), Some(RouteUrl::parse("/menus?tab=code")?));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Default)]
pub struct LinkAliases {
    from: Matcher,
    to: Vec<Pattern>,
}

impl LinkAliases {
    /// No aliases.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an alias: a URL `from` reads becomes the URL `to` writes with
    /// the same parameters. Both are route patterns; `to` may only use
    /// names `from` captures. Query pairs of the link that `from` does not
    /// read go along unchanged. Two aliases matching the same URLs are a
    /// [`TableError::Conflict`].
    pub fn alias(mut self, from: &str, to: &str) -> Result<Self, TableError> {
        let target = Pattern::parse(to).map_err(|error| TableError::Pattern {
            pattern: to.to_owned(),
            error,
        })?;
        let source = Pattern::parse(from).map_err(|error| TableError::Pattern {
            pattern: from.to_owned(),
            error,
        })?;
        if let Some(missing) = target
            .names()
            .find(|name| !source.names().any(|n| n == *name))
        {
            return Err(TableError::Pattern {
                pattern: to.to_owned(),
                error: RoutePatternError::InvalidName(missing.to_owned()),
            });
        }
        self.from.add(from)?;
        self.to.push(target);
        Ok(self)
    }

    /// How many aliases there are.
    pub fn len(&self) -> usize {
        self.to.len()
    }

    /// Whether there is none.
    pub fn is_empty(&self) -> bool {
        self.to.is_empty()
    }

    /// The route URL an alias makes of `url`, if one matches: the target's
    /// segments with the captured values, then its query names, then the
    /// link's query pairs the alias did not read. Nothing is encoded and
    /// read again: the values stay decoded.
    pub fn rewrite(&self, url: &RouteUrl) -> Option<RouteUrl> {
        let found = self.from.find(url)?;
        let target = self.to.get(found.index)?;
        let source = self.from.pattern(found.index)?;
        let mut segments = Vec::new();
        for segment in target.segments() {
            match segment {
                Segment::Static(text) => segments.push(text.clone()),
                Segment::Param(name) => {
                    segments.push(found.params.get(name).first()?.to_owned());
                }
                Segment::Rest(name) => {
                    segments.extend(found.params.get(name).values().iter().cloned());
                }
            }
        }
        let mut query = Vec::new();
        for name in target.query_names() {
            for value in found.params.get(name).values() {
                query.push((name.clone(), value.clone()));
            }
        }
        query.extend(
            url.query()
                .iter()
                .filter(|(key, _)| !source.query_names().iter().any(|n| n == key))
                .cloned(),
        );
        Some(RouteUrl::from_parts(segments, query))
    }
}
