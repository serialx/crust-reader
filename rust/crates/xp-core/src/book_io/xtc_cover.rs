#![forbid(unsafe_code)]
//! Cover transaction over caller-owned files and pixel buffers.
#![forbid(unsafe_code)]

use super::xtc_image::{self, Thumbnail};
use crate::book::residual_abi::*;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Info {
    pub width: u16,
    pub height: u16,
    pub depth: u8,
}

pub trait Cover {
    fn exists(&mut self) -> bool;
    fn ready(&mut self) -> bool;
    fn has_pages(&mut self) -> bool;
    fn setup(&mut self);
    fn first_page(&mut self) -> Option<Info>;
    fn generate_cover(&mut self) -> bool;
    fn copy(&mut self) -> bool;
    fn prepare(&mut self, bitmap: usize, row: usize, plan: Option<Thumbnail>) -> bool;
    fn load(&mut self) -> bool;
    fn open_image(&mut self) -> bool;
    fn render(&mut self);
    fn log(&mut self, event: u32, bytes: usize);
}

pub fn generate(s: &mut impl Cover, thumb: bool, height: i32) -> bool {
    if s.exists() {
        return true;
    }
    if !s.ready() {
        s.log(
            if thumb {
                XP_BOOK_XTC_LOG_THUMB_UNLOADED
            } else {
                XP_BOOK_XTC_LOG_COVER_UNLOADED
            },
            0,
        );
        return false;
    }
    if !s.has_pages() {
        s.log(XP_BOOK_XTC_LOG_NO_PAGES, 0);
        return false;
    }
    s.setup();
    let Some(info) = s.first_page() else {
        s.log(XP_BOOK_XTC_LOG_PAGE_INFO, 0);
        return false;
    };
    let plan = if thumb {
        Some(xtc_image::thumbnail(info.width, info.height, height))
    } else {
        None
    };
    if plan.as_ref().is_some_and(|p| p.scale >= 1.0) {
        if !s.generate_cover() {
            return false;
        }
        if !s.copy() {
            return false;
        }
        s.log(XP_BOOK_XTC_LOG_COPIED, 0);
        return s.exists();
    }
    let bitmap = crate::xtc::bitmap_size(info.width, info.height, info.depth) as usize;
    let row = if let Some(p) = &plan {
        ((p.width as u32).div_ceil(32) * 4) as usize
    } else if info.depth == 2 {
        ((info.width as u32 * 2).div_ceil(32) * 4) as usize
    } else {
        0
    };
    if !s.prepare(bitmap, row, plan) {
        s.log(
            if thumb {
                XP_BOOK_XTC_LOG_THUMB_OOM
            } else {
                XP_BOOK_XTC_LOG_COVER_OOM
            },
            bitmap + row,
        );
        return false;
    }
    if !s.load() {
        s.log(
            if thumb {
                XP_BOOK_XTC_LOG_THUMB_READ
            } else {
                XP_BOOK_XTC_LOG_COVER_READ
            },
            0,
        );
        return false;
    }
    if !s.open_image() {
        s.log(
            if thumb {
                XP_BOOK_XTC_LOG_THUMB_OPEN
            } else {
                XP_BOOK_XTC_LOG_COVER_OPEN
            },
            0,
        );
        return false;
    }
    s.render();
    s.log(
        if thumb {
            XP_BOOK_XTC_LOG_THUMB_DONE
        } else {
            XP_BOOK_XTC_LOG_COVER_DONE
        },
        0,
    );
    true
}
