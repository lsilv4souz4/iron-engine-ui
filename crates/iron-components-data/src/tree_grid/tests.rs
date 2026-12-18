//! Filter, cell editing and export of the treegrid.

use super::*;
use crate::data_grid_model::{CellEditor, ColumnFilter, TextMatch};
use crate::tree_view::{TreeNode, VecTreeProvider};

// Ids (breadth first): 0 Project, 1 Garden, 2 Foundation, 3 Walls,
// 4 Concrete, 5 Bricks.
const PROJECT: NodeId = 0;
const FOUNDATION: NodeId = 2;
const WALLS: NodeId = 3;
const BRICKS: NodeId = 5;

fn provider() -> VecTreeProvider {
    VecTreeProvider::new(vec![
        TreeNode::new("Project")
            .with_cell("cost", 1200i64)
            .with_cell("note", "main")
            .with_children(vec![
                TreeNode::new("Foundation")
                    .with_cell("cost", 700i64)
                    .with_cell("note", "done")
                    .with_child(TreeNode::new("Concrete").with_cell("cost", 400i64)),
                TreeNode::new("Walls")
                    .with_cell("cost", 500i64)
                    .with_child(TreeNode::new("Bricks").with_cell("cost", 300i64)),
            ]),
        TreeNode::new("Garden").with_cell("cost", 50i64),
    ])
}

fn grid() -> Md3TreeGrid {
    Md3TreeGrid::new(
        vec![
            Column::new("name", "Item"),
            Column::new("cost", "Cost")
                .with_editor(CellEditor::Integer)
                .with_validator(|v| match v {
                    CellValue::Integer(n) if *n < 0 => Err("negative".to_owned()),
                    _ => Ok(()),
                }),
            Column::new("note", "Note").with_editor(CellEditor::Text),
        ],
        "name",
        provider(),
    )
    .with_locale(Locale::EnUs)
}

fn labels(grid: &Md3TreeGrid) -> Vec<String> {
    (0..grid.visible_len())
        .map(|i| grid.cell_text(i, 0))
        .collect()
}

fn key(grid: &mut Md3TreeGrid, code: KeyCode, shift: bool) -> EventResponse {
    grid.handle_event(
        &DomEvent::new(DomEventKind::KeyDown {
            key_code: code.vk(),
            shift,
            ctrl: false,
            alt: false,
        }),
        LayoutRect::default(),
    )
}

fn contains(text: &str) -> ColumnFilter {
    ColumnFilter::Text {
        mode: TextMatch::Contains,
        value: text.to_owned(),
    }
}

/// Types `text` into the open text editor.
fn type_text(grid: &mut Md3TreeGrid, text: &str) {
    let field = grid
        .content
        .last_mut()
        .and_then(|h| h.children_mut().first_mut())
        .and_then(|w| {
            w.as_any_mut()
                .downcast_mut::<iron_controls::inputs::Md3TextField>()
        });
    match field {
        Some(f) => f.set_value(text),
        None => {
            if let Some(f) = grid
                .content
                .last_mut()
                .and_then(|h| h.children_mut().first_mut())
                .and_then(|w| {
                    w.as_any_mut()
                        .downcast_mut::<iron_controls::number_field::Md3NumberField>()
                })
            {
                f.set_value(text.parse().unwrap_or(f64::NAN));
            }
        }
    }
}

// ----------------------------------------------------------------- filter

#[test]
fn filter_lists_matches_with_open_ancestors_and_keeps_the_user_expansion() {
    let mut g = grid();
    g.expand(0, true);
    assert_eq!(labels(&g), ["Project", "Foundation", "Walls", "Garden"]);

    g.set_filter("name", Some(contains("brick")));
    assert_eq!(labels(&g), ["Project", "Walls", "Bricks"]);
    assert!(g.is_expanded(WALLS), "an ancestor of a match is shown open");
    assert_eq!(g.filter_match_count(), Some(1));
    assert!(g.filter("name").is_some());
    // The user's own expansion is untouched.
    assert_eq!(g.expanded_nodes(), vec![PROJECT]);

    // Closing an opened ancestor lasts while the filter is on…
    let walls = g.row_of(WALLS).unwrap_or(usize::MAX);
    assert!(g.expand(walls, false));
    assert_eq!(labels(&g), ["Project", "Walls"]);
    assert_eq!(g.expanded_nodes(), vec![PROJECT]);

    // …and clearing the filter brings the earlier expansion back.
    g.clear_filters();
    assert_eq!(labels(&g), ["Project", "Foundation", "Walls", "Garden"]);
    assert!(!g.is_expanded(WALLS));
    assert_eq!(g.filter_match_count(), None);
    assert_eq!(g.filter_count_text(), "");
}

#[test]
fn filters_combine_with_and_over_tree_and_value_columns() {
    let mut g = grid();
    g.set_filter(
        "cost",
        Some(ColumnFilter::NumberRange {
            min: Some(600.0),
            max: None,
        }),
    );
    // Project (1200) and Foundation (700) pass; Foundation's parent is open.
    assert_eq!(labels(&g), ["Project", "Foundation"]);
    assert_eq!(g.filter_match_count(), Some(2));
    assert!(g.filter_count_text().contains('2'));

    g.set_filter("name", Some(contains("FOUND")));
    assert_eq!(labels(&g), ["Project", "Foundation"]);
    assert_eq!(g.filter_match_count(), Some(1));

    // An inactive filter removes the column's filter.
    g.set_filter("name", Some(contains("")));
    assert!(g.filter("name").is_none());
    // A filter of an unknown column is ignored.
    g.set_filter("missing", Some(contains("x")));
    assert!(g.filter("missing").is_none());
}

#[test]
fn a_filter_without_matches_lists_nothing_and_children_of_a_match_stay_hidden() {
    let mut g = grid();
    g.set_filter("name", Some(contains("zzz")));
    assert_eq!(g.visible_len(), 0);
    g.set_filter("name", Some(contains("walls")));
    assert_eq!(labels(&g), ["Project", "Walls"]);
    // Walls matches but its child does not: not a branch under the filter.
    let walls = g.row_of(WALLS).unwrap_or(usize::MAX);
    assert!(!g.expand(walls, true));
    assert_eq!(g.row_of(BRICKS), None);
}

#[test]
fn removing_the_filtered_column_ends_its_filter() {
    let mut g = grid();
    g.set_filter("note", Some(contains("done")));
    assert_eq!(labels(&g), ["Project", "Foundation"]);
    assert!(g.remove_column("note"));
    assert!(g.filter("note").is_none());
    assert_eq!(labels(&g), ["Project", "Garden"]);
}

// ---------------------------------------------------------------- editing

#[test]
fn f2_opens_the_editor_and_enter_commits_reporting_the_node() {
    let edits: Rc<RefCell<Vec<TreeCellEdit>>> = Rc::default();
    let seen = edits.clone();
    let mut g = grid().with_on_cell_edit(move |e| seen.borrow_mut().extend_from_slice(e));
    g.expand(0, true);
    let row = g.row_of(FOUNDATION).unwrap_or(usize::MAX);
    g.focus_at(Some(row), 1);
    assert_eq!(key(&mut g, KeyCode::F2, false), EventResponse::Consumed);
    assert!(g.is_editing());
    // The cell under the editor is drawn empty.
    assert_eq!(g.cols.borrow().editing, Some((FOUNDATION, 1)));

    type_text(&mut g, "750");
    key(&mut g, KeyCode::Enter, false);
    assert!(!g.is_editing());
    assert_eq!(g.cols.borrow().editing, None);
    assert_eq!(g.cell_text(row, 1), "750");
    assert_eq!(
        *edits.borrow(),
        vec![TreeCellEdit {
            node: FOUNDATION,
            column: "cost".to_owned(),
            old: CellValue::Integer(700),
            new: CellValue::Integer(750),
        }]
    );
}

#[test]
fn a_refused_value_keeps_the_editor_and_escape_cancels() {
    let mut g = grid();
    g.focus_at(Some(0), 1);
    assert!(g.begin_edit());
    type_text(&mut g, "-5");
    key(&mut g, KeyCode::Enter, false);
    assert!(g.is_editing(), "the validator refused the value");
    assert_eq!(g.edit_error(), Some("negative"));
    key(&mut g, KeyCode::Escape, false);
    assert!(!g.is_editing());
    assert_eq!(
        g.shared.borrow().provider.cell(PROJECT, "cost"),
        CellValue::Integer(1200)
    );
}

#[test]
fn tab_moves_to_the_next_editable_cell_and_skips_the_tree_column() {
    let mut g = grid();
    g.focus_at(Some(0), 1);
    assert!(g.begin_edit());
    key(&mut g, KeyCode::Tab, false);
    assert!(g.is_editing());
    assert_eq!(g.focus_cell(), (1, 2));
    // Past the last column: the next row's first editable cell.
    key(&mut g, KeyCode::Tab, false);
    assert_eq!(g.focus_cell(), (2, 1));
    key(&mut g, KeyCode::Tab, true);
    assert_eq!(g.focus_cell(), (1, 2));
    g.cancel_edit();
}

#[test]
fn enter_on_the_tree_column_activates_and_not_editable_cells_refuse() {
    let mut g = grid();
    g.focus_at(Some(0), 0);
    key(&mut g, KeyCode::Enter, false);
    assert!(!g.is_editing());
    assert!(g.is_expanded(PROJECT), "Enter toggled the expansion");
    assert!(!g.begin_edit(), "the tree column has no editor");
    // Row navigation edits nothing.
    let mut rows = grid().with_row_navigation(true);
    rows.focus_at(Some(0), 1);
    assert!(!rows.begin_edit());
}

#[test]
fn an_edit_under_a_filter_filters_again() {
    let mut g = grid();
    g.set_filter(
        "cost",
        Some(ColumnFilter::NumberRange {
            min: Some(600.0),
            max: None,
        }),
    );
    let row = g.row_of(FOUNDATION).unwrap_or(usize::MAX);
    g.focus_at(Some(row), 1);
    assert!(g.begin_edit());
    type_text(&mut g, "100");
    key(&mut g, KeyCode::Enter, false);
    assert_eq!(labels(&g), ["Project"]);
}

fn min_cost(min: f64) -> Option<ColumnFilter> {
    Some(ColumnFilter::NumberRange {
        min: Some(min),
        max: None,
    })
}

/// Node and column of the open editor.
fn editing(g: &Md3TreeGrid) -> Option<(NodeId, usize)> {
    g.editing.as_ref().map(|s| (s.node, s.col))
}

#[test]
fn only_a_change_of_filter_announces_the_count() {
    use iron_engine_core::core::accessibility::take_announcements;
    let mut g = grid();
    let _ = take_announcements();
    g.set_filter("cost", min_cost(400.0));
    let count = g.filter_count_text();
    assert!(take_announcements().iter().any(|a| a.text == count));
    // A refresh under the same filter says nothing.
    g.refresh();
    assert!(take_announcements().is_empty());
    // A committed edit says what changed, not the count again.
    let row = g.row_of(WALLS).unwrap_or(usize::MAX);
    g.focus_at(Some(row), 1);
    assert!(g.begin_edit());
    type_text(&mut g, "450");
    key(&mut g, KeyCode::Enter, false);
    let said = take_announcements();
    assert!(!said.is_empty());
    assert!(said.iter().all(|a| a.text != g.filter_count_text()));
    // A new filter is news again.
    g.set_filter("cost", min_cost(600.0));
    let count = g.filter_count_text();
    assert!(take_announcements().iter().any(|a| a.text == count));
}

#[test]
fn tab_after_a_commit_that_hides_the_row_edits_the_next_listed_node() {
    const CONCRETE: NodeId = 4;
    let mut g = grid();
    g.set_filter("cost", min_cost(400.0));
    assert_eq!(labels(&g), ["Project", "Foundation", "Concrete", "Walls"]);
    // Concrete's cost drops under the filter: its row leaves the list.
    let row = g.row_of(CONCRETE).unwrap_or(usize::MAX);
    g.focus_at(Some(row), 1);
    assert!(g.begin_edit());
    type_text(&mut g, "100");
    key(&mut g, KeyCode::Tab, false);
    assert_eq!(labels(&g), ["Project", "Foundation", "Walls"]);
    // The next cell was Concrete's note; Concrete is gone, so the edit
    // goes to the first editable cell of the row after it, not to the
    // cell at the old row index (Walls' note).
    assert_eq!(editing(&g), Some((WALLS, 1)));
}

#[test]
fn tab_after_a_commit_finds_the_next_cell_by_node() {
    let mut g = grid();
    g.set_filter("cost", min_cost(400.0));
    // Foundation's note is edited; Tab goes on to Concrete's cost, the
    // next row, whatever the relist does to the indexes.
    let row = g.row_of(FOUNDATION).unwrap_or(usize::MAX);
    g.focus_at(Some(row), 2);
    assert!(g.begin_edit());
    type_text(&mut g, "poured");
    key(&mut g, KeyCode::Tab, false);
    assert_eq!(editing(&g), Some((4, 1)));
    // Shift+Tab from Concrete's cost back to Foundation's note.
    key(&mut g, KeyCode::Tab, true);
    assert_eq!(editing(&g), Some((FOUNDATION, 2)));
}

#[test]
fn vec_tree_provider_writes_and_adds_cells() {
    let mut p = provider();
    assert!(p.is_editable());
    assert_eq!(p.set_cell(BRICKS, "cost", CellValue::Integer(9)), Ok(()));
    assert_eq!(p.cell(BRICKS, "cost"), CellValue::Integer(9));
    assert_eq!(p.set_cell(BRICKS, "new", CellValue::Bool(true)), Ok(()));
    assert_eq!(p.cell(BRICKS, "new"), CellValue::Bool(true));
    assert!(p.set_cell(99, "cost", CellValue::Empty).is_err());
}

// ----------------------------------------------------------------- export

#[test]
fn csv_lists_the_displayed_rows_depth_first_with_the_tree_column_indented() {
    let mut g = grid();
    g.expand(0, true);
    let walls = g.row_of(WALLS).unwrap_or(usize::MAX);
    g.expand(walls, true);
    let csv = g.export_csv();
    assert_eq!(
        csv,
        "\u{feff}Item,Cost,Note\r\n\
         Project,1200,main\r\n\
         \"  Foundation\",700,done\r\n\
         \"  Walls\",500,\r\n\
         \"    Bricks\",300,\r\n\
         Garden,50,\r\n"
    );
    assert_eq!(g.csv_delimiter(), ',');
    // Under a filter the export follows what is listed.
    g.set_filter("name", Some(contains("concrete")));
    assert_eq!(
        g.export_delimited(';'),
        "Item;Cost;Note\r\nProject;1200;main\r\n\"  Foundation\";700;done\r\n\"    Concrete\";400;\r\n"
    );
}

#[test]
fn xlsx_holds_the_same_sheet() {
    let mut g = grid().with_label("Budget");
    g.expand(0, true);
    let sheet = g.export_sheet();
    assert_eq!(sheet.name, "Budget");
    assert_eq!(sheet.header, ["Item", "Cost", "Note"]);
    assert_eq!(sheet.rows.len(), g.visible_len());
    assert_eq!(
        sheet.rows.get(1).and_then(|r| r.first()),
        Some(&CellValue::Text(format!(
            "{}Foundation",
            " ".repeat(EXPORT_INDENT)
        )))
    );
    assert_eq!(
        sheet.rows.get(1).and_then(|r| r.get(1)),
        Some(&CellValue::Integer(700))
    );
    let bytes = g.export_xlsx();
    assert!(bytes.starts_with(b"PK"));
    assert_eq!(bytes, sheet.encode());
}
