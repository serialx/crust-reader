#![forbid(unsafe_code)]
use crate::{reader_chrome::list::Theme, scene::Rect};
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Layout {
    pub theme: Theme,
    pub bezel: Rect,
    pub preview_percent: i16,
    pub preview_padding: i16,
    pub side_padding: i16,
    pub tab_spacing: i16,
    pub underline: i16,
    pub full_slot: u8,
    pub reserved: u8,
}
