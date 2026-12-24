//! Where the boxes of a window stand over one another: the layers and the
//! order the touch hit test ranks them by. An accessibility tree does not say
//! it, so building one notes the hit boxes it is built with.

use std::collections::HashMap;

use crate::core::interaction::WidgetHitBox;
use crate::core::widget::WidgetId;
use crate::layout::LayoutRect;

/// Widgets remembered before the ones that are gone are dropped.
const MOST: usize = 4096;

/// How many layers above a scroll area or a page a box is one that stands over
/// the whole window (a sheet, a dialog, a snackbar: half of the range up) and
/// not one that belongs to the page (a floating panel, a menu).
const OVER_THE_WINDOW: u32 = u32::MAX / 4;

/// One box of a widget in the stack.
#[derive(Debug, Clone, Copy)]
pub(super) struct Place {
    layer: u32,
    /// Position among all the boxes: in one layer the last drawn is on top.
    order: usize,
    rect: LayoutRect,
}

impl Place {
    /// Whether this box is drawn over `other`.
    pub(super) fn is_over(&self, other: &Place) -> bool {
        (self.layer, self.order) > (other.layer, other.order)
    }

    /// Whether this box stands over the window that `other` is part of: it is
    /// not held by `other`, and scrolling `other` leaves it where it is.
    pub(super) fn is_over_the_window_of(&self, other: &Place) -> bool {
        self.layer.saturating_sub(other.layer) >= OVER_THE_WINDOW
    }
}

/// The lowest and the highest box of one widget: its own, and a menu, a
/// panel or a handle it draws over the page.
#[derive(Debug, Clone, Copy)]
pub(super) struct Boxes {
    pub(super) lowest: Place,
    highest: Place,
}

impl Boxes {
    /// The box that holds a part drawn at `part`.
    pub(super) fn holding(&self, part: &LayoutRect) -> Place {
        let (x, y) = (part.x + part.width * 0.5, part.y + part.height * 0.5);
        if self.highest.rect.contains_point(x, y) {
            self.highest
        } else {
            self.lowest
        }
    }
}

#[derive(Default)]
struct Book {
    widgets: HashMap<WidgetId, (Boxes, u64)>,
    tree: u64,
}

iron_thread_store::thread_store! {
    static BOOK: std::cell::RefCell<Option<Book>> = const { std::cell::RefCell::new(None) };
}

/// Notes the boxes a tree is built with.
pub(crate) fn note(hits: &[WidgetHitBox]) {
    if hits.is_empty() {
        return;
    }
    let _ = BOOK.try_with(|book| {
        let mut book = book.borrow_mut();
        let book = book.get_or_insert_with(Book::default);
        book.tree = book.tree.wrapping_add(1);
        let tree = book.tree;
        for (order, hit) in hits.iter().enumerate() {
            let place = Place {
                layer: hit.z_layer,
                order,
                rect: hit.rect,
            };
            let alone = Boxes {
                lowest: place,
                highest: place,
            };
            let (boxes, seen) = book.widgets.entry(hit.id).or_insert((alone, tree));
            if *seen != tree {
                (*boxes, *seen) = (alone, tree);
            } else if place.is_over(&boxes.highest) {
                boxes.highest = place;
            } else if boxes.lowest.is_over(&place) {
                boxes.lowest = place;
            }
        }
        // This tree and the one before it (another window) stay.
        if book.widgets.len() > hits.len().saturating_mul(2).max(MOST) {
            book.widgets
                .retain(|_, (_, seen)| tree.wrapping_sub(*seen) <= 1);
        }
    });
}

/// The boxes noted for the widgets that `wanted` accepts, by widget id.
pub(super) fn boxes(wanted: impl Fn(WidgetId) -> bool) -> HashMap<u64, Boxes> {
    BOOK.try_with(|book| {
        let book = book.borrow();
        let widgets = book.iter().flat_map(|book| &book.widgets);
        widgets
            .filter(|(id, _)| wanted(**id))
            .map(|(id, (boxes, _))| (id.0, *boxes))
            .collect()
    })
    .unwrap_or_default()
}
