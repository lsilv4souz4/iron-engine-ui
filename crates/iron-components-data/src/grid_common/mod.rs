//! Pieces shared by [`Md3DataGrid`](crate::data_grid::Md3DataGrid) and
//! [`Md3TreeGrid`](crate::tree_grid::Md3TreeGrid): one filter predicate,
//! one cell editor (the same widgets, keys and validation) and one export
//! path (CSV text and the XLSX sheet). Each grid keeps only what is its own:
//! which rows it walks and where it stores the state.

mod edit;
mod export;
mod filter;

pub(crate) use edit::*;
pub(crate) use export::*;
pub use export::{GridExportError, GridExportFormat};
pub(crate) use filter::*;
