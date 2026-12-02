//! A column width that is not a finite number is
//! refused, and a saved state that carries one is an error, never a column
//! with a width of NaN or infinity. Each test builds its own grid: no shared
//! state, no timers.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
use crate::support;
use crate::support::grid::grid_mut;
use support::*;

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    CellValue, Column, ColumnPin, ColumnState, ColumnStateEntry, ColumnWidth, Md3DataGrid,
    VecRowProvider,
};

const W: f32 = 900.0;
const H: f32 = 520.0;

fn grid() -> Md3DataGrid {
    let ids = vec!["nome".to_string(), "valor".to_string()];
    let data = (0..3)
        .map(|i| vec![CellValue::Text(format!("Linha {i}")), CellValue::Integer(i)])
        .collect();
    let columns = vec![
        Column::new("nome", "Nome").with_width(ColumnWidth::Fixed(160.0)),
        Column::new("valor", "Valor").with_width(ColumnWidth::Fixed(140.0)),
    ];
    Md3DataGrid::new(columns, VecRowProvider::new(ids, data)).with_height(H)
}

fn width_in_state(g: &Md3DataGrid, id: &str) -> Option<f32> {
    g.column_state()
        .columns
        .iter()
        .find(|c| c.id == id)
        .and_then(|c| c.width)
}

#[test]
fn a_non_finite_column_width_is_refused_and_the_previous_width_stays() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid());
    Frame::draw(&mut root, W, H);
    let g = grid_mut(&mut root)?;
    g.set_column_width("nome", 233.0);
    assert_eq!(g.column_width("nome"), Some(233.0));
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        g.set_column_width("nome", bad);
        assert_eq!(
            g.column_width("nome"),
            Some(233.0),
            "a width of {bad} is refused; the layout keeps 233"
        );
        assert_eq!(
            width_in_state(g, "nome"),
            Some(233.0),
            "a width of {bad} is not saved"
        );
    }
    Ok(())
}

#[test]
fn a_saved_width_that_is_not_finite_is_a_codec_error_on_its_line() {
    for bad in ["NaN", "inf", "-inf"] {
        let text = format!("iron-grid-columns 1\ncol a {bad} n 0\n");
        let err = ColumnState::decode(&text).err();
        assert!(
            err.is_some_and(|e| e.line == 2),
            "`col a {bad} n 0` is refused on line 2"
        );
    }
}

#[test]
fn a_state_entry_with_a_non_finite_width_keeps_the_previous_width() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid());
    Frame::draw(&mut root, W, H);
    let g = grid_mut(&mut root)?;
    g.set_column_width("nome", 233.0);
    let mut state = g.column_state();
    for entry in state.columns.iter_mut().filter(|c| c.id == "nome") {
        entry.width = Some(f32::NAN);
    }
    g.set_column_state(&state);
    assert_eq!(g.column_width("nome"), Some(233.0));
    assert_eq!(width_in_state(g, "nome"), Some(233.0));
    // A state with no entry for the column also keeps it; the codec is the
    // only way text becomes a state, so this is the in-memory path.
    let other = ColumnState {
        columns: vec![ColumnStateEntry {
            id: "valor".into(),
            width: Some(f32::INFINITY),
            pin: ColumnPin::None,
            hidden: false,
        }],
        ..ColumnState::default()
    };
    let before = g.column_width("valor");
    g.set_column_state(&other);
    assert_eq!(g.column_width("valor"), before);
    Ok(())
}
