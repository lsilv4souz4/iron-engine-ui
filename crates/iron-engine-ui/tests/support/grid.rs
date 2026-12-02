#![allow(dead_code)]

use super::*;

pub fn grid_of(root: &dyn Widget) -> Result<&Md3DataGrid, String> {
    root.as_any()
        .downcast_ref::<Md3DataGrid>()
        .ok_or_else(|| "not a Md3DataGrid".to_string())
}

pub fn grid_mut(root: &mut Box<dyn Widget>) -> Result<&mut Md3DataGrid, String> {
    root.as_any_mut()
        .downcast_mut::<Md3DataGrid>()
        .ok_or_else(|| "not a Md3DataGrid".to_string())
}
