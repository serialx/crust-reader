#![forbid(unsafe_code)]
//! Drawing decisions on the locked canvas. No renderer or allocation here.

use super::manifest::Family;
use xp_ui::{
    scene::Rect,
    updates::{state::*, view::*},
};

pub struct List<'a> {
    pub families: &'a [Family],
    pub visible: &'a [i32],
}

#[derive(Clone, Copy)]
pub enum Row {
    Missing,
    Newer,
    Family(i32),
}

impl List<'_> {
    fn items(&self) -> impl Iterator<Item = &Family> {
        self.visible
            .iter()
            .filter_map(|&i| self.families.get(i as usize))
    }
    pub fn special(&self) -> (bool, bool) {
        (
            self.items().any(|f| !f.installed),
            self.items().any(|f| f.update),
        )
    }
    pub fn count(&self) -> usize {
        let (missing, newer) = self.special();
        self.visible.len() + missing as usize + newer as usize
    }
    pub fn row(&self, i: i32) -> Row {
        let (missing, newer) = self.special();
        if missing && i == 0 {
            return Row::Missing;
        }
        if newer && i == missing as i32 {
            return Row::Newer;
        }
        let index = i.wrapping_sub(missing as i32 + newer as i32);
        Row::Family(self.visible.get(index as usize).copied().unwrap_or(-1))
    }
    pub fn total(&self, update: bool) -> usize {
        self.items()
            .filter(|f| if update { f.update } else { !f.installed })
            .fold(0usize, |sum, f| sum.wrapping_add(f.total as usize))
    }
    pub fn confirm(&self, index: i32) -> u8 {
        if self.visible.is_empty() {
            return EMPTY;
        }
        match self.row(index) {
            Row::Newer => 38, // STR_UPDATE
            Row::Family(i)
                if self
                    .families
                    .get(i as usize)
                    .is_some_and(|f| f.installed && !f.update) =>
            {
                12
            } // STR_DELETE
            _ => 15,          // STR_DOWNLOAD
        }
    }
}

pub fn member(f: &Family, group: i32) -> bool {
    group <= 0 || f.mask & 1u32.checked_shl((group - 1) as u32).unwrap_or(0) != 0
}

pub const EMPTY: u8 = 255;
pub fn title(kind: u8, recovery: bool) -> u8 {
    match kind {
        OTA => 38,
        SD if recovery => 32,
        SD => 36,
        FONTS => 20,
        CACHE => 10,
        _ => EMPTY,
    }
}

pub fn hints(kind: u8, rows: bool, confirm: impl FnOnce() -> u8) -> [u8; 4] {
    let back = if kind == 1 { 3 } else { 1 };
    let action = match kind {
        2 => 37,
        3 => 30,
        4 => confirm(),
        5 => 35,
        _ => EMPTY,
    };
    if matches!(kind, 2 | 3) || (kind == 4 && rows) {
        [back, action, 14, 13]
    } else {
        [back, action, EMPTY, EMPTY]
    }
}

// Slots 0..45 are the translations in labels::IDS. The remaining slots
// borrow the native strings and the two inline progress buffers.
pub fn slot(handle: u32, ota: bool) -> u8 {
    match handle {
        CHECKING => 4,
        UPDATING => 43,
        NO_UPDATE => 29,
        UPDATE_FAILED => 42,
        UPDATE_COMPLETE => 41,
        POWER_HINT => 31,
        VALIDATING => 44,
        POWER_WARNING => 19,
        RESTART_HINT => 34,
        RECOVERY_HINT => 33,
        LOADING_FONTS => 25,
        NO_FONTS => 28,
        FONT_INSTALLED => 21,
        FONT_FAILED => 22,
        CLEARING => 6,
        CLEARED => 2,
        CLEAR_FAILED => 8,
        CHECK_SERIAL => 5,
        DETAIL..=PERCENT => 45 + (handle - DETAIL) as u8,
        POPUP_TITLE if ota => 26,
        POPUP_TITLE => 10,
        POPUP_BODY => 9,
        CANCEL => 3,
        ACCEPT if ota => 38,
        ACCEPT => 7,
        _ => EMPTY,
    }
}

pub fn region(kind: u8, bar: Rect, screen: Rect, line: i32, spacing: i32) -> Rect {
    let height = match kind {
        OTA => i32::from(screen.h) - i32::from(bar.y),
        FONTS => i32::from(bar.h) + line + 15,
        _ => i32::from(bar.h) + line + 2 * spacing,
    };
    Rect {
        x: 0,
        y: bar.y,
        w: screen.w,
        h: height as i16,
    }
}

#[cfg(not(feature = "band-only"))]
#[derive(PartialEq, Debug)]
pub enum Paint {
    Skip,
    Draw,
    Full,
}
#[cfg(not(feature = "band-only"))]
pub fn buffered(kind: u8, last: u32, next: u32, a4: bool, window: bool) -> Paint {
    if a4 && matches!(kind, OTA | SD) && last <= 100 {
        if window && next / 10 == last / 10 {
            return Paint::Skip;
        }
        if !window && last >= 10 {
            return Paint::Full;
        }
    }
    Paint::Draw
}

pub fn filter(families: &[Family], indices: &mut [i32], group: i32) -> usize {
    let mut count = 0;
    for (dst, (i, _)) in indices.iter_mut().zip(
        families
            .iter()
            .enumerate()
            .filter(|(_, f)| member(f, group)),
    ) {
        *dst = i as i32;
        count += 1;
    }
    count
}
