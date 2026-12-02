//! Parts of the search bar for clicks (`Part`).

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Part {
    Bar,
    Leading,
    Action(usize),
    Clear,
}

pub(super) type QueryCallback = Rc<dyn Fn(&str)>;
pub(super) type IndexCallback = Rc<dyn Fn(usize)>;
pub(super) type ToggleCallback = Rc<dyn Fn(bool)>;
