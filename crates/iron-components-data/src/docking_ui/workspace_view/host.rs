//! Implementation of the `DockingHost` protocol for `DockWorkspaceView`.

use super::*;

impl super::super::DockingHost for DockWorkspaceView {
    fn workspace(&self) -> Option<&DockWorkspaceView> {
        Some(self)
    }
    fn workspace_mut(&mut self) -> Option<&mut DockWorkspaceView> {
        Some(self)
    }
}
