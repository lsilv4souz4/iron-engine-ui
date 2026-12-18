//! The four components with a multiple selection share one setter: the
//! same signature, the same error and the same rule (R84 audit 2,
//! finding 2). One index with no item refuses the whole call and leaves
//! the selection as it was.

use iron_components::widgets::{
    ButtonGroupItem, ButtonGroupSelection, ButtonGroupVariant, ListItem, ListSelection,
    Md3ButtonGroup, Md3List, Md3SegmentedButton, Md3Select, SegmentedButtonMode,
    SegmentedButtonSegment, SelectIndexError,
};

/// The one signature of `set_selected_indices`.
type Setter<T> = fn(&mut T, &[usize]) -> Result<(), SelectIndexError>;

const SELECT: Setter<Md3Select> = Md3Select::set_selected_indices;
const LIST: Setter<Md3List> = Md3List::set_selected_indices;
const GROUP: Setter<Md3ButtonGroup> = Md3ButtonGroup::set_selected_indices;
const SEGMENTED: Setter<Md3SegmentedButton> = Md3SegmentedButton::set_selected_indices;

const NAMES: [&str; 3] = ["One", "Two", "Three"];

fn select() -> Md3Select {
    Md3Select::new("Pick", NAMES).with_multiple(true)
}

fn list() -> Md3List {
    Md3List::new("Pick", NAMES.map(ListItem::new).to_vec()).with_selection(ListSelection::Multi)
}

fn group() -> Md3ButtonGroup {
    Md3ButtonGroup::new(
        "Pick",
        NAMES.map(ButtonGroupItem::text).to_vec(),
        ButtonGroupVariant::default(),
    )
    .with_selection(ButtonGroupSelection::Multi)
}

fn segmented() -> Result<Md3SegmentedButton, Box<dyn std::error::Error>> {
    let segments = NAMES.map(SegmentedButtonSegment::new).to_vec();
    Ok(Md3SegmentedButton::new(
        "Pick",
        segments,
        SegmentedButtonMode::Multi,
    )?)
}

/// Runs the same calls on one component and reports what it kept.
fn check<T>(
    name: &str,
    mut widget: T,
    set: Setter<T>,
    selected: fn(&T) -> Vec<usize>,
) -> Result<(), String> {
    let refused = Err(SelectIndexError { index: 3, len: 3 });
    if set(&mut widget, &[0, 2]) != Ok(()) || selected(&widget) != [0, 2] {
        return Err(format!("{name}: a valid call selects"));
    }
    if set(&mut widget, &[1, 3]) != refused {
        return Err(format!("{name}: an index with no item is the error"));
    }
    if selected(&widget) != [0, 2] {
        return Err(format!("{name}: a refused call changes nothing"));
    }
    if set(&mut widget, &[]) != Ok(()) || !selected(&widget).is_empty() {
        return Err(format!("{name}: empty clears"));
    }
    Ok(())
}

#[test]
fn every_multiple_selection_refuses_an_index_with_no_item_the_same_way(
) -> Result<(), Box<dyn std::error::Error>> {
    check("select", select(), SELECT, Md3Select::selected_indices)?;
    check("list", list(), LIST, Md3List::selected_indices)?;
    check(
        "button group",
        group(),
        GROUP,
        Md3ButtonGroup::selected_indices,
    )?;
    check(
        "segmented button",
        segmented()?,
        SEGMENTED,
        Md3SegmentedButton::selected_indices,
    )?;
    Ok(())
}

/// Changing one segment has its own name, and the same error.
#[test]
fn a_segment_is_selected_alone_by_its_own_setter() -> Result<(), Box<dyn std::error::Error>> {
    let mut b = segmented()?;
    b.set_segment_selected(1, true)?;
    b.set_segment_selected(2, true)?;
    b.set_segment_selected(1, false)?;
    assert_eq!(b.selected_indices(), vec![2]);
    assert_eq!(
        b.set_segment_selected(5, true),
        Err(SelectIndexError { index: 5, len: 3 })
    );
    assert_eq!(
        b.selected_indices(),
        vec![2],
        "a refused call changes nothing"
    );
    Ok(())
}
