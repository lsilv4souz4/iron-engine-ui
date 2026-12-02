//! Virtual list of 100,000 items, a catalog in a virtual grid and a data
//! grid of 50,000 rows with sorting, pagination and selection. It only
//! composes public library APIs; the page opens at rest.

use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::presentation::Label;
use iron_engine_ui::core::conductor::{current_main_handle, TaskHandle};
use iron_engine_ui::core::graph::{untrack, Effect, ListSignal, Signal};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::prelude::{ButtonVariant, Md3Button, Md3Text, Prop};
use iron_engine_ui::widgets::{
    CellAlign, CellEditor, CellValue, Column, ColumnWidth, ItemHeight, ListItemProvider,
    ListRowProvider, ListSelection, Md3DataGrid, Md3Deferred, Md3VirtualGrid, Md3VirtualList,
    VecRowProvider,
};

const FRUITS: [&str; 8] = [
    "Apple", "Banana", "Cherry", "Date", "Fig", "Grape", "Kiwi", "Mango",
];
const CITIES: [&str; 6] = ["Lima", "Oslo", "Rome", "Cairo", "Seoul", "Quito"];

/// Deterministic, out-of-order values for the grid.
fn amount(i: usize) -> f64 {
    ((i as u64).wrapping_mul(2_654_435_761) % 1_000_000) as f64 / 100.0
}

fn customers(rows: usize) -> VecRowProvider {
    let data = (0..rows)
        .map(|i| {
            vec![
                CellValue::Integer(i as i64 + 1),
                CellValue::Text(format!("Customer {}", i + 1)),
                CellValue::Text(CITIES[i % CITIES.len()].to_string()),
                CellValue::Bool(i % 3 != 0),
                CellValue::Number(amount(i)),
            ]
        })
        .collect();
    VecRowProvider::new(["id", "name", "city", "active", "amount"], data)
}

/// One task of the keyed list.
#[derive(Debug, Clone, PartialEq)]
struct Task {
    id: u64,
    done: bool,
}

/// A list of 10 000 tasks in a `ListSignal`, shown with rows that read
/// their task by key. Marking a task wakes only its row; inserting or
/// removing builds only the row that enters the window.
fn keyed_list_section() -> FlexContainer {
    let tasks = ListSignal::new(
        (1..=10_000).map(|id| Task { id, done: false }).collect(),
        |t: &Task| t.id,
    );
    let mut col = FlexContainer::col();
    col.style.width = iron_engine_ui::css::values::CssValue::Percent(100.0);
    let mut buttons = wrap_row(8.0);
    let list = tasks.clone();
    buttons.add_child(
        Md3Button::new(tr("Toggle task 3"), ButtonVariant::Tonal).with_on_click(move || {
            list.update_key(3, |t| t.done = !t.done);
        }),
    );
    let list = tasks.clone();
    let next = std::rc::Rc::new(std::cell::Cell::new(10_001_u64));
    buttons.add_child(
        Md3Button::new(tr("Insert at the top"), ButtonVariant::Tonal).with_on_click(move || {
            let id = next.get();
            next.set(id + 1);
            list.insert(0, Task { id, done: false });
        }),
    );
    let list = tasks.clone();
    buttons.add_child(
        Md3Button::new(tr("Remove the first"), ButtonVariant::Tonal).with_on_click(move || {
            let _ = list.remove(0);
        }),
    );
    col.add_child(buttons);
    let list = tasks.clone();
    col.add_child(Md3Text::new(Prop::derived(move || {
        let revision = list.revision_signal().get();
        let done = list
            .with(|all| all.iter().filter(|t| t.done).count())
            .unwrap_or(0);
        if is_pt() {
            format!("Revisão {revision} · {done} feitas de {}", list.len())
        } else {
            format!("Revision {revision} · {done} done of {}", list.len())
        }
    })));
    let provider = ListItemProvider::reactive(
        tasks,
        |list: &ListSignal<Task>, key| {
            let list = list.clone();
            Box::new(Md3Text::new(Prop::derived(move || {
                list.with_key(key, |t| {
                    let mark = if t.done { "●" } else { "○" };
                    if is_pt() {
                        format!("{mark} Tarefa {}", t.id)
                    } else {
                        format!("{mark} Task {}", t.id)
                    }
                })
                .unwrap_or_default()
            }))) as Box<dyn Widget>
        },
        |t: &Task| {
            if is_pt() {
                format!("Tarefa {}{}", t.id, if t.done { ", feita" } else { "" })
            } else {
                format!("Task {}{}", t.id, if t.done { ", done" } else { "" })
            }
        },
    );
    col.add_child(
        Md3VirtualList::new(provider, ItemHeight::Fixed(48.0))
            .with_label(tr("Tasks"))
            .with_height(240.0),
    );
    col
}

/// One sale of the editable grid over a `ListSignal`.
#[derive(Debug, Clone, PartialEq)]
struct Sale {
    id: u64,
    product: String,
}

/// The sales 1..=40 in reverse order (every position changes), without
/// `skip` when given.
fn sales_reversed(skip: Option<u64>, names: &ListSignal<Sale>) -> Vec<Sale> {
    (1..=40_u64)
        .rev()
        .filter(|id| Some(*id) != skip)
        .map(|id| Sale {
            id,
            product: names
                .get_key(id)
                .map(|s| s.product)
                .unwrap_or_else(|| format!("Item {id}")),
        })
        .collect()
}

/// An editable grid over a `ListSignal`. The buttons replace the whole
/// list 3 s later, as a server update would, so there is time to open an
/// editor first: with the same ids the editor follows its row; without the
/// edited sale the edit ends without writing.
fn edit_during_replace_section() -> FlexContainer {
    let sales = ListSignal::new(
        (1..=40_u64)
            .map(|id| Sale {
                id,
                product: format!("Item {id}"),
            })
            .collect(),
        |s: &Sale| s.id,
    );
    // 1: replace with the same ids; 2: replace without sale 3. Written by
    // the timer (which needs a `Send` value), applied by the effect.
    let command = Signal::new(0_u32);
    let replaced = Signal::new(0_u32);
    let list = sales.clone();
    let _apply = Effect::new(move || {
        let what = command.get();
        untrack(|| {
            let skip = match what {
                1 => None,
                2 => Some(3),
                _ => return,
            };
            list.set(sales_reversed(skip, &list));
            replaced.update(|n| *n += 1);
        });
    });
    let timer: std::rc::Rc<std::cell::RefCell<Option<TaskHandle>>> = Default::default();
    let schedule = move |what: u32| {
        let Some(main) = current_main_handle() else {
            return;
        };
        let job = main.run_after(std::time::Duration::from_millis(3000), move |_| {
            command.set(0);
            command.set(what);
        });
        *timer.borrow_mut() = job.ok();
    };
    let mut col = FlexContainer::col();
    col.style.width = iron_engine_ui::css::values::CssValue::Percent(100.0);
    let mut buttons = wrap_row(8.0);
    let later = schedule.clone();
    buttons.add_child(
        Md3Button::new(
            tr("Replace the list in 3 s (same ids)"),
            ButtonVariant::Tonal,
        )
        .with_on_click(move || later(1)),
    );
    let later = schedule;
    buttons.add_child(
        Md3Button::new(
            tr("Replace the list in 3 s without sale 3"),
            ButtonVariant::Tonal,
        )
        .with_on_click(move || later(2)),
    );
    col.add_child(buttons);
    let list = sales.clone();
    col.add_child(Md3Text::new(Prop::derived(move || {
        let product = list
            .with_key(3, |s| s.product.clone())
            .unwrap_or_else(|| tr("does not exist").into());
        if is_pt() {
            format!("Trocas da lista: {} · Venda 3: {product}", replaced.get())
        } else {
            format!("List replacements: {} · Sale 3: {product}", replaced.get())
        }
    })));
    let rows = ListRowProvider::new(sales)
        .column("id", |s: &Sale| CellValue::Integer(s.id as i64))
        .column("product", |s: &Sale| CellValue::Text(s.product.clone()))
        .with_setter(|s: &mut Sale, column, value| match (column, value) {
            ("product", CellValue::Text(t)) => {
                s.product = t;
                Ok(())
            }
            _ => Err(tr("only the product is editable").into()),
        });
    col.add_child(
        Md3DataGrid::new(
            vec![
                Column::new("id", tr("Sale")).with_width(ColumnWidth::Fixed(110.0)),
                Column::new("product", tr("Sale product")).with_editor(CellEditor::Text),
            ],
            rows,
        )
        .with_label(tr("Editable sales"))
        .with_height(280.0),
    );
    col
}

/// "Data A" page: list, catalog and grid.
pub fn data_grid_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(Label::new(
        tr("Virtual list: 100,000 items, multiple selection (Shift+arrows, Ctrl+A) and type-ahead search"),
    ));
    col.add_child(
        Md3VirtualList::from_labels(100_000, |i| {
            format!("{} {}", FRUITS[i % FRUITS.len()], i + 1)
        })
        .with_label(tr("Fruits"))
        .with_selection(ListSelection::Multi)
        .with_height(320.0),
    );

    col.add_child(Label::new(tr(
        "Reactive list by key: 10,000 tasks in a ListSignal; toggling one wakes only its row",
    )));
    col.add_child(keyed_list_section());

    col.add_child(Label::new(
        tr("Edit while the whole list is replaced: the editor follows the row by id; without the sale, the edit ends"),
    ));
    col.add_child(edit_during_replace_section());

    col.add_child(Label::new(tr(
        "Catalog in a virtual grid: columns by width, arrows in two dimensions",
    )));
    col.add_child(
        Md3VirtualGrid::from_labels(100_000, 120.0, 160.0, |i| {
            if is_pt() {
                format!("Produto {}", i + 1)
            } else {
                format!("Product {}", i + 1)
            }
        })
        .with_label(tr("Catalog"))
        .with_selection(ListSelection::Single)
        .with_height(360.0),
    );

    col.add_child(Label::new(tr(
        "Data grid: 50,000 rows, sorting (Shift+click adds), pagination and selection",
    )));
    let columns = vec![
        Column::new("id", tr("Code"))
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(110.0)),
        Column::new("name", tr("Name")).with_sortable(true),
        Column::new("city", tr("City"))
            .with_sortable(true)
            .with_width(ColumnWidth::Auto),
        Column::new("active", tr("Active"))
            .with_width(ColumnWidth::Fixed(96.0))
            .with_align(CellAlign::Center),
        Column::new("amount", tr("Amount ($)"))
            .with_sortable(true)
            .with_width(ColumnWidth::Fixed(150.0)),
    ];
    // Rows generated on the compute executor; the grid mounts in a later frame.
    col.add_child(
        Md3Deferred::background(
            || customers(50_000),
            move |rows| {
                Box::new(
                    Md3DataGrid::new(columns, rows)
                        .with_label(tr("Customers"))
                        .with_selection(ListSelection::Multi)
                        .with_pagination(25, [10, 25, 50, 100])
                        .with_view_toggle(true)
                        .with_responsive_cards(true)
                        .with_height(520.0),
                ) as Box<dyn Widget>
            },
        )
        .with_placeholder_height(520.0)
        .with_staggered(true),
    );
    Box::new(col)
}
