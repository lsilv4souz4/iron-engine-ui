//! The same API where there is no Direct3D 11: nothing can be made.
#![allow(missing_docs)] // Documented in `device.rs` and `compose.rs`.

use crate::{Adapter, DebugMessage, Error, Frame, Stats};
use std::time::Duration;

/// Never made on this system.
#[derive(Debug)]
pub enum Gpu {}

/// Never made on this system.
#[derive(Debug)]
pub enum Target {}

pub fn wait_signal(_: isize, _: Duration) -> bool {
    true
}

pub fn extended_white(_: isize) -> Option<f32> {
    None
}

impl Gpu {
    pub fn new() -> Result<Self, Error> {
        Err(Error::Unsupported)
    }
    pub fn with_debug_layer() -> Result<Option<Self>, Error> {
        Err(Error::Unsupported)
    }
    pub fn take_debug_messages(&self) -> Result<Vec<DebugMessage>, Error> {
        match *self {}
    }
    pub fn adapter(&self) -> &Adapter {
        match *self {}
    }
    pub fn driver_version(&self) -> &str {
        match *self {}
    }
    pub fn target(&self, _: isize, _: [u32; 2], _: u32) -> Result<Target, Error> {
        match *self {}
    }
    pub fn see_through_target(&self, _: isize, _: [u32; 2], _: u32) -> Result<Target, Error> {
        match *self {}
    }
    pub fn extended_target(
        &self,
        _: isize,
        _: [u32; 2],
        _: u32,
        _: bool,
        _: f32,
    ) -> Result<Target, Error> {
        match *self {}
    }
    pub fn offscreen(&self, _: [u32; 2]) -> Result<Target, Error> {
        match *self {}
    }
    pub fn resize(&self, _: &mut Target, _: [u32; 2]) -> Result<(), Error> {
        match *self {}
    }
    pub fn draw(&mut self, _: &mut Target, _: &Frame<'_>) -> Result<Stats, Error> {
        match *self {}
    }
    pub fn present(&self, _: &Target) -> Result<(), Error> {
        match *self {}
    }
    pub fn read_pixels(&self, _: &Target) -> Result<Vec<u8>, Error> {
        match *self {}
    }
    pub fn collect_freed(&self) {
        match *self {}
    }
    pub fn drew_all_text(&self) -> bool {
        match *self {}
    }
    pub fn release_idle_capacity(&mut self) {
        match *self {}
    }
}

impl Target {
    pub fn size(&self) -> [u32; 2] {
        match *self {}
    }
    pub fn frame_signal(&self) -> Option<isize> {
        match *self {}
    }
    pub fn white(&self) -> Option<f32> {
        match *self {}
    }
    pub fn set_white(&mut self, _: f32) {
        match *self {}
    }
    pub fn release_surfaces(&mut self, _: bool) {
        match *self {}
    }
    pub fn surface_bytes(&self) -> u64 {
        match *self {}
    }
}
