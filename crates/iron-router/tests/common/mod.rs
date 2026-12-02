//! A route enum written by hand, without the `routes!` macro: the shape of
//! a small app with two tabs, a login screen and a modal filter.
#![allow(dead_code)]

use std::sync::OnceLock;

use iron_router::{Matcher, Routable, RouteError, RouteUrl};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tab {
    Cameras,
    Plates,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    Login,
    Cameras,
    Camera { id: u32 },
    Plates { search: Option<String>, page: u32 },
    Filter,
    Edit { id: u32 },
}

const PATTERNS: [&str; 6] = [
    "/login",
    "/cameras",
    "/cameras/:id",
    "/plates?:search&:page",
    "/plates/filter",
    "/cameras/:id/edit",
];

fn matcher() -> Result<&'static Matcher, RouteError> {
    static TABLE: OnceLock<Result<Matcher, iron_router::TableError>> = OnceLock::new();
    TABLE
        .get_or_init(|| Matcher::from_patterns(PATTERNS))
        .as_ref()
        .map_err(|error| RouteError::Table(error.clone()))
}

impl Routable for Route {
    type Tab = Tab;

    fn from_url(url: &RouteUrl) -> Result<Self, RouteError> {
        let found = matcher()?.find(url).ok_or(RouteError::NotFound)?;
        let p = &found.params;
        Ok(match found.index {
            0 => Self::Login,
            1 => Self::Cameras,
            2 => Self::Camera { id: p.parse("id")? },
            3 => Self::Plates {
                search: p.parse("search")?,
                page: p.parse_or("page", || 1)?,
            },
            4 => Self::Filter,
            _ => Self::Edit { id: p.parse("id")? },
        })
    }

    fn to_url(&self) -> String {
        let (index, id, search, page) = match self {
            Self::Login => (0, None, None, None),
            Self::Cameras => (1, None, None, None),
            Self::Camera { id } => (2, Some(*id), None, None),
            Self::Plates { search, page } => (3, None, search.clone(), Some(*page)),
            Self::Filter => (4, None, None, None),
            Self::Edit { id } => (5, Some(*id), None, None),
        };
        let Ok(matcher) = matcher() else {
            return String::from("/");
        };
        let Some(pattern) = matcher.pattern(index) else {
            return String::from("/");
        };
        pattern.format(&mut |name, out| match name {
            "id" => out.extend(id.map(|v| v.to_string())),
            "search" => out.extend(search.clone()),
            "page" => out.extend(page.filter(|p| *p != 1).map(|v| v.to_string())),
            _ => {}
        })
    }

    fn shell(&self) -> Option<Tab> {
        match self {
            Self::Cameras | Self::Camera { .. } | Self::Edit { .. } => Some(Tab::Cameras),
            Self::Plates { .. } => Some(Tab::Plates),
            Self::Login | Self::Filter => None,
        }
    }

    fn present(&self) -> bool {
        matches!(self, Self::Filter)
    }

    fn nest(&self) -> Option<Self> {
        match self {
            Self::Camera { .. } => Some(Self::Cameras),
            Self::Edit { id } => Some(Self::Camera { id: *id }),
            _ => None,
        }
    }

    fn tab_root(tab: Tab) -> Option<Self> {
        Some(match tab {
            Tab::Cameras => Self::Cameras,
            Tab::Plates => Self::Plates {
                search: None,
                page: 1,
            },
        })
    }
}
