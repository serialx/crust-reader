#![allow(unsafe_code)]
//! Shared command storage and synchronous list services for firmware adapters.
mod storage;
use super::view;
use crate::scene::{Command, Rect, Refresh, Scene};
pub use crate::utility::owner::Memory;
use core::ffi::CStr;
pub use storage::Commands;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Log {
    Enter,
    Exit,
    Arena(usize),
    Build,
    Paint,
    Scroll(i32),
}

/// # Safety
/// Model locks serialize input and publication. Render has one caller; lifecycle
/// changes exclude rendering. Callbacks retain no loans and cannot reenter render.
pub unsafe trait Host {
    type Memory: Memory;
    fn lock(&self) -> impl Drop + '_;
    /// Translations are immutable built-in table strings, including their NUL.
    fn translate(&self, id: u16) -> &'static CStr;
    fn layout(&self, out: &mut view::Layout);
    fn width(&self, text: &CStr, font: i32, style: u8) -> i32;
    fn height(&self, text: &CStr, font: i32, style: u8, lines: u8, width: i16) -> i32;
    fn line(&self, font: i32) -> i32;
    type Painted<'a>;
    fn paint<'a>(
        &self,
        scene: &'a Scene<'_>,
        arena: &'a Commands<Self::Memory>,
        labels: &[&'static CStr; 6],
        resources: &mut impl Resources,
    ) -> Option<Self::Painted<'a>>;
    fn text(&self, command: &Command, clip: Rect, text: &CStr);
    fn chrome(&self, command: &Command, clip: Rect, title: &CStr, icon: u8);
    fn footer(&self);
    fn refresh(&self, refresh: Refresh);
    fn request_update(&self);
    fn haptic(&self);
    fn home(&self);
    fn theme_reload(&self);
    fn log(&self, event: Log);
}
pub trait Resources {
    fn valid(&self, handle: u32, generation: u32) -> bool;
    fn paint(&mut self, command: &Command, clip: Rect);
}
