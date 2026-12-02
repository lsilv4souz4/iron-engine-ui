//! An `Md3DataGrid` over a `ListSignal` (`ListRowProvider`): a row
//! changed in place redraws alone, with the totals. Inserting,
//! removing and moving rows, and updates under sorting or a filter, place
//! only the changed rows (no whole refresh), with the order a refresh gives.
//! An open editor follows its row through those changes.
#![allow(clippy::unwrap_used, clippy::unreachable)]
use crate::support;
use support::*;

use iron_engine_ui::core::graph::{batch, ListSignal};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;

const W: f32 = 640.0;
const H: f32 = 400.0;

#[derive(Clone, Debug, PartialEq)]
struct Sale {
    id: u64,
    product: String,
    amount: f64,
}

fn sales(n: u64) -> ListSignal<Sale> {
    ListSignal::new(
        (0..n)
            .map(|id| Sale {
                id,
                product: format!("Produto {id}"),
                amount: 1.0,
            })
            .collect(),
        |s: &Sale| s.id,
    )
}

fn grid(list: &ListSignal<Sale>) -> Box<dyn Widget> {
    grid_with(list, Column::new("product", "Produto"))
}

/// The same grid with the product column editable as text.
fn editable_grid(list: &ListSignal<Sale>) -> Box<dyn Widget> {
    grid_with(
        list,
        Column::new("product", "Produto").with_editor(CellEditor::Text),
    )
}

fn grid_with(list: &ListSignal<Sale>, product: Column) -> Box<dyn Widget> {
    let rows = ListRowProvider::new(list.clone())
        .column("product", |s: &Sale| CellValue::Text(s.product.clone()))
        .column("amount", |s: &Sale| CellValue::Number(s.amount))
        .with_setter(|s: &mut Sale, column, value| match (column, value) {
            ("product", CellValue::Text(t)) => {
                s.product = t;
                Ok(())
            }
            _ => Err("only the product".into()),
        });
    Box::new(
        Md3DataGrid::new(
            vec![
                product,
                Column::new("amount", "Valor").with_aggregate(Aggregate::Sum),
            ],
            rows,
        )
        .with_height(H),
    )
}

fn dg(root: &dyn Widget) -> &Md3DataGrid {
    root.as_any()
        .downcast_ref::<Md3DataGrid>()
        .unwrap_or_else(|| unreachable!("a grid"))
}

fn dg_mut(root: &mut Box<dyn Widget>) -> &mut Md3DataGrid {
    root.as_any_mut()
        .downcast_mut::<Md3DataGrid>()
        .unwrap_or_else(|| unreachable!("a grid"))
}

fn settle(root: &mut Box<dyn Widget>) {
    for _ in 0..3 {
        Frame::draw(root, W, H);
    }
}

#[test]
fn one_changed_sale_of_ten_thousand_redraws_its_row_and_the_total() {
    let list = sales(10_000);
    let mut root = grid(&list);
    settle(&mut root);
    let refreshes = dg(root.as_ref()).refresh_count();
    let built = dg(root.as_ref()).row_build_count();
    assert_eq!(
        dg(root.as_ref()).footer_value("amount"),
        Some(CellValue::Number(10_000.0))
    );

    list.update_key(2, |s| {
        s.product = "Promoção".into();
        s.amount = 101.0;
    });
    settle(&mut root);
    let g = dg(root.as_ref());
    assert_eq!(g.refresh_count(), refreshes, "no whole refresh");
    assert_eq!(g.row_build_count(), built + 1, "only row 2");
    assert_eq!(g.cell_text(2, 0), "Promoção");
    assert_eq!(g.footer_value("amount"), Some(CellValue::Number(10_100.0)));

    // A row off screen: the total follows, no row is built.
    list.update_key(9_999, |s| s.amount = 2.0);
    settle(&mut root);
    let g = dg(root.as_ref());
    assert_eq!(g.row_build_count(), built + 1);
    assert_eq!(g.footer_value("amount"), Some(CellValue::Number(10_101.0)));
    assert_eq!(g.refresh_count(), refreshes);
}

#[test]
fn inserting_or_removing_rows_builds_only_the_new_row() {
    let list = sales(100);
    let mut root = grid(&list);
    settle(&mut root);
    let refreshes = dg(root.as_ref()).refresh_count();
    let built = dg(root.as_ref()).row_build_count();
    batch(|| {
        list.insert(
            0,
            Sale {
                id: 500,
                product: "Novo".into(),
                amount: 5.0,
            },
        );
        list.remove_key(10);
    });
    settle(&mut root);
    let g = dg(root.as_ref());
    assert_eq!(g.refresh_count(), refreshes, "no whole refresh");
    assert_eq!(g.row_build_count(), built + 1, "only the new row");
    assert_eq!(g.visible_row_count(), 100);
    assert_eq!(g.row_at(0), Some(0));
    assert_eq!(g.cell_text(0, 0), "Novo");
    assert_eq!(g.footer_value("amount"), Some(CellValue::Number(104.0)));
}

#[test]
fn a_sorted_grid_moves_an_updated_row_to_its_place() {
    let list = sales(50);
    let mut root = grid(&list);
    dg_mut(&mut root).set_sort(vec![SortKey {
        column: "product".into(),
        direction: SortDirection::Ascending,
    }]);
    settle(&mut root);
    let order: Vec<_> = (0..5).map(|v| dg(root.as_ref()).row_at(v)).collect();
    let refreshes = dg(root.as_ref()).refresh_count();
    list.update_key(order[0].unwrap() as u64, |s| s.product = "Zzz".into());
    settle(&mut root);
    let g = dg(root.as_ref());
    assert_eq!(g.refresh_count(), refreshes, "no whole refresh");
    let now: Vec<_> = (0..4).map(|v| g.row_at(v)).collect();
    assert_eq!(now, order[1..], "the others move up");
    assert_eq!(g.row_at(49), order[0], "\"Zzz\" sorts last");
}

/// The whole visible order (the grid has no pages here).
fn visible(root: &dyn Widget) -> Vec<usize> {
    let g = dg(root);
    (0..g.visible_row_count())
        .map(|v| g.row_at(v).unwrap())
        .collect()
}

/// splitmix64, seeded: every run checks the same steps.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

#[test]
fn incremental_order_matches_a_refresh_under_sorting_and_a_filter() {
    for (seed, descending) in [(1_u64, false), (2, true), (3, false)] {
        let mut rng = Rng(seed);
        let list = ListSignal::new(
            (0..60_u64)
                .map(|id| Sale {
                    id,
                    product: format!("P{}", rng.below(7)),
                    amount: rng.below(10) as f64,
                })
                .collect(),
            |s: &Sale| s.id,
        );
        let mut root = grid(&list);
        let direction = if descending {
            SortDirection::Descending
        } else {
            SortDirection::Ascending
        };
        let g = dg_mut(&mut root);
        g.set_sort(vec![SortKey {
            column: "product".into(),
            direction,
        }]);
        if seed != 3 {
            g.set_filter(
                "amount",
                Some(ColumnFilter::NumberRange {
                    min: Some(2.0),
                    max: Some(7.0),
                }),
            );
        }
        settle(&mut root);
        let start = dg(root.as_ref()).refresh_count();
        let mut next_id = 1_000_u64;
        for step in 0..80_u64 {
            let len = list.len();
            batch(|| {
                for _ in 0..1 + rng.below(3) {
                    match rng.below(4) {
                        0 => {
                            next_id += 1;
                            list.insert(
                                rng.below(len + 1),
                                Sale {
                                    id: next_id,
                                    product: format!("P{}", rng.below(7)),
                                    amount: rng.below(10) as f64,
                                },
                            );
                        }
                        1 if list.len() > 1 => {
                            list.remove(rng.below(list.len()));
                        }
                        2 if list.len() > 1 => {
                            list.move_item(rng.below(list.len()), rng.below(list.len()));
                        }
                        _ => {
                            let index = rng.below(list.len());
                            let product = format!("P{}", rng.below(7));
                            let amount = rng.below(10) as f64;
                            list.update(index, |s| {
                                s.product = product;
                                s.amount = amount;
                            });
                        }
                    }
                }
            });
            settle(&mut root);
            assert_eq!(
                dg(root.as_ref()).refresh_count(),
                start + step,
                "seed {seed}"
            );
            let incremental = visible(root.as_ref());
            let footer = dg(root.as_ref()).footer_value("amount");
            // The same grid refreshed whole is the reference.
            dg_mut(&mut root).refresh();
            settle(&mut root);
            assert_eq!(
                incremental,
                visible(root.as_ref()),
                "seed {seed}, step {step}"
            );
            assert_eq!(footer, dg(root.as_ref()).footer_value("amount"));
            let g = dg(root.as_ref());
            for v in 0..g.visible_row_count().min(5) {
                let row = g.row_at(v).unwrap();
                let product = list.get(row).unwrap().product;
                assert_eq!(g.cell_text(row, 0), product, "seed {seed}, step {step}");
            }
        }
    }
}

#[test]
fn custom_cells_are_rebuilt_when_positions_shift() {
    let list = sales(30);
    let shown = list.clone();
    let rows = ListRowProvider::new(list.clone())
        .column("product", |s: &Sale| CellValue::Text(s.product.clone()));
    let mut root: Box<dyn Widget> = Box::new(
        Md3DataGrid::new(
            vec![Column::new("product", "Produto").with_cell(move |row| {
                let text = shown.get(row).map(|s| s.product).unwrap_or_default();
                Box::new(Md3Text::new(text)) as Box<dyn Widget>
            })],
            rows,
        )
        .with_height(H),
    );
    settle(&mut root);
    let built = dg(root.as_ref()).row_build_count();
    list.insert(
        0,
        Sale {
            id: 99,
            product: "Primeiro".into(),
            amount: 1.0,
        },
    );
    settle(&mut root);
    let g = dg(root.as_ref());
    assert_eq!(g.refresh_count(), 0);
    assert!(
        g.row_build_count() > built + 1,
        "rows built from positions are rebuilt"
    );
    assert_eq!(g.row_at(0), Some(0));
    assert_eq!(list.get(0).unwrap().product, "Primeiro");
}

#[test]
fn editing_a_cell_writes_through_the_list() {
    let list = sales(10);
    let mut root = grid(&list);
    settle(&mut root);
    let result = dg_mut(&mut root)
        .update_provider(|p| p.set_cell(3, "product", CellValue::Text("Editado".into())));
    assert!(result.is_ok());
    assert_eq!(list.get_key(3).unwrap().product, "Editado");
    settle(&mut root);
    assert_eq!(dg(root.as_ref()).cell_text(3, 0), "Editado");
}

/// Focuses the grid, opens the editor on view row `row` (1-based) of the
/// product column and types `text` after what is there.
fn edit(root: &mut Box<dyn Widget>, row: usize, text: &str) {
    let frame = Frame::draw(root, W, H);
    let rect = frame.boxes.get(&root.id()).copied().unwrap();
    let id = root.id();
    root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
    dg_mut(root).focus_cell_at(row, 0);
    assert!(dg_mut(root).begin_edit());
    for e in KeyDsl::type_text(text) {
        root.dispatch_event_to_target(id, &e, rect);
    }
}

/// Products of every sale but `except`, unchanged.
fn untouched(list: &ListSignal<Sale>, except: Option<u64>) -> bool {
    (0..list.len()).all(|i| {
        let s = list.get(i).unwrap();
        Some(s.id) == except || s.product == format!("Produto {}", s.id) || s.id >= 100
    })
}

#[test]
fn the_editor_follows_its_row_when_rows_are_inserted_above() {
    let list = sales(30);
    let mut root = editable_grid(&list);
    settle(&mut root);
    edit(&mut root, 3, "X");
    list.insert(
        0,
        Sale {
            id: 100,
            product: "Primeiro".into(),
            amount: 1.0,
        },
    );
    settle(&mut root);
    let g = dg(root.as_ref());
    assert!(g.is_editing());
    assert_eq!(g.focus_cell().0, 4, "the editor moved down with its row");
    assert!(dg_mut(&mut root).commit_edit());
    let edited = list.get_key(2).unwrap().product;
    assert!(edited.contains('X') && edited != "Produto 2", "{edited}");
    assert!(untouched(&list, Some(2)));
    assert_eq!(list.get_key(100).unwrap().product, "Primeiro");
}

#[test]
fn the_editor_follows_its_row_when_it_moves() {
    let list = sales(30);
    let mut root = editable_grid(&list);
    settle(&mut root);
    edit(&mut root, 3, "X");
    list.move_item(2, 10);
    settle(&mut root);
    assert_eq!(dg(root.as_ref()).focus_cell().0, 11);
    assert!(dg_mut(&mut root).commit_edit());
    assert!(list.get(10).unwrap().product.contains('X'));
    assert!(untouched(&list, Some(2)));
}

#[test]
fn removing_the_edited_row_cancels_the_edit() {
    let list = sales(30);
    let mut root = editable_grid(&list);
    settle(&mut root);
    edit(&mut root, 3, "X");
    list.remove(2);
    settle(&mut root);
    assert!(!dg(root.as_ref()).is_editing());
    assert!(untouched(&list, None), "nothing written");
    // Removing another row keeps the edit, on its row.
    edit(&mut root, 5, "Y");
    list.remove(0);
    settle(&mut root);
    let g = dg(root.as_ref());
    assert!(g.is_editing());
    assert_eq!(g.focus_cell().0, 4);
    assert!(dg_mut(&mut root).commit_edit());
    let edited = list.get_key(5).unwrap().product;
    assert!(edited.contains('Y'), "{edited}");
    assert!(untouched(&list, Some(5)));
}

#[test]
fn a_sorted_grid_moves_the_editor_with_its_row() {
    let list = sales(30);
    let mut root = editable_grid(&list);
    let g = dg_mut(&mut root);
    g.set_sort(vec![SortKey {
        column: "product".into(),
        direction: SortDirection::Ascending,
    }]);
    settle(&mut root);
    let row = dg(root.as_ref()).row_at(4).unwrap();
    let id = list.get(row).unwrap().id;
    edit(&mut root, 5, "X");
    list.push(Sale {
        id: 100,
        product: "AAA".into(),
        amount: 1.0,
    });
    settle(&mut root);
    let g = dg(root.as_ref());
    assert_eq!(g.row_at(0), Some(30), "the new sale sorts first");
    assert!(g.is_editing());
    assert_eq!(g.focus_cell().0, 6);
    assert!(dg_mut(&mut root).commit_edit());
    assert!(list.get_key(id).unwrap().product.contains('X'));
    assert!(untouched(&list, Some(id)));
}

/// Sales 0..n in reverse order, with the products renamed (the whole list
/// replaced: every position changes).
fn reversed(n: u64, skip: Option<u64>) -> Vec<Sale> {
    (0..n)
        .rev()
        .filter(|id| Some(*id) != skip)
        .map(|id| Sale {
            id,
            product: format!("Produto {id}"),
            amount: 2.0,
        })
        .collect()
}

#[test]
fn replacing_the_whole_list_keeps_the_editor_on_its_row_by_id() {
    let list = sales(30);
    let mut root = editable_grid(&list);
    settle(&mut root);
    edit(&mut root, 3, "X"); // sale 2
    list.set(reversed(30, None));
    settle(&mut root);
    let g = dg(root.as_ref());
    assert!(g.is_editing(), "the id is still there");
    assert_eq!(g.focus_cell().0, 28, "sale 2 is now at position 27");
    assert!(dg_mut(&mut root).commit_edit());
    let edited = list.get_key(2).unwrap().product;
    assert!(edited.contains('X'), "{edited}");
    assert!(untouched(&list, Some(2)));
}

#[test]
fn replacing_the_whole_list_without_the_edited_id_ends_the_edit() {
    let list = sales(30);
    let mut root = editable_grid(&list);
    settle(&mut root);
    edit(&mut root, 3, "X"); // sale 2
    list.set(reversed(30, Some(2)));
    settle(&mut root);
    assert!(!dg(root.as_ref()).is_editing());
    assert!(untouched(&list, None), "nothing written");
}

/// A provider over the same list that does not say where an id is
/// ([`RowProvider::row_of_key`] left at its default).
struct NoIds(ListRowProvider<Sale>);

impl RowProvider for NoIds {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn key(&self, row: usize) -> u64 {
        self.0.key(row)
    }
    fn cell(&self, row: usize, column: &str) -> CellValue {
        self.0.cell(row, column)
    }
    fn set_cell(&mut self, row: usize, column: &str, value: CellValue) -> Result<(), String> {
        self.0.set_cell(row, column, value)
    }
    fn is_editable(&self) -> bool {
        self.0.is_editable()
    }
    fn change_signal(&self) -> Option<iron_engine_ui::core::graph::Signal<u64>> {
        self.0.change_signal()
    }
    fn take_changes(
        &mut self,
    ) -> Option<iron_engine_ui::core::graph::Changes<iron_engine_ui::core::graph::ListPatch>> {
        self.0.take_changes()
    }
}

#[test]
fn replacing_the_whole_list_ends_the_edit_when_the_provider_has_no_ids() {
    let list = sales(30);
    let rows = ListRowProvider::new(list.clone())
        .column("product", |s: &Sale| CellValue::Text(s.product.clone()))
        .with_setter(|s: &mut Sale, _, value| match value {
            CellValue::Text(t) => {
                s.product = t;
                Ok(())
            }
            _ => Err("text".into()),
        });
    let mut root: Box<dyn Widget> = Box::new(
        Md3DataGrid::new(
            vec![Column::new("product", "Produto").with_editor(CellEditor::Text)],
            NoIds(rows),
        )
        .with_height(H),
    );
    settle(&mut root);
    edit(&mut root, 3, "X");
    list.set(reversed(30, None));
    settle(&mut root);
    assert!(
        !dg(root.as_ref()).is_editing(),
        "nothing says where the row went"
    );
    assert!(untouched(&list, None));
}
