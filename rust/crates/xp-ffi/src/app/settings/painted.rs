//! The Settings list owners share the same synchronous view builder.
//! Only the stable PaintedList and command tail survive a prepare. The layout
//! callbacks borrow the frame for this call and are never used for replay.
#![forbid(unsafe_code)]
#[cfg(all(feature = "display-uc8253", crust_shipping))]
pub(in crate::app) mod recorded;
use super::{NativeHost, NativeMemory, PaintedList};
use crate::app::scene::list_host::Rows;
use xp_core::i18n::ids::*;
use xp_ui::{
    model::ListState,
    settings::{
        hits,
        root::{Commands, Host},
        settings_ffi as list, view,
    },
};

pub(in crate::app) struct Frame {
    pub snapshot: ListState,
    pub next: ListState,
    pub hits: hits::Layout,
    layout: view::Layout,
}

pub(in crate::app) type Arena = Commands<NativeMemory>;

// The status list must keep its replay receipt even when its rows fill
// the entire 32-command scene. The C3 host checks the tail size at build time.
pub(super) fn receipt_slots(kind: u8) -> u16 {
    if cfg!(feature = "display-uc8253") && kind == xp_ui::settings::protocol::STATUS_BAR {
        2
    } else {
        0
    }
}

impl Frame {
    pub(in crate::app) fn configure(
        &mut self,
        host: &NativeHost,
        list: &mut PaintedList,
        kind: u8,
        select: u16,
    ) {
        // The band host maps hints in place, so restore logical order every time.
        if kind == xp_ui::settings::protocol::SYNC {
            list.footer = [
                host.translate(STR_BACK).as_ptr(),
                c"".as_ptr(),
                c"".as_ptr(),
                c"".as_ptr(),
            ];
        } else if list.remap_captions.is_null() {
            list.footer =
                [STR_BACK, select, STR_DIR_UP, STR_DIR_DOWN].map(|id| host.translate(id).as_ptr());
        }
        host.layout(&mut self.layout);
        self.layout.kind = kind;
        self.layout.flags |= list.remap_error;
    }
    #[cfg(not(feature = "band-only"))]
    pub(in crate::app) fn layout(&self) -> &view::Layout {
        &self.layout
    }
    #[inline(never)]
    pub(in crate::app) fn layout_rows(
        &mut self,
        rows: &mut Rows<'_>,
        n: u16,
        arena: &mut Commands<NativeMemory>,
    ) -> Option<view::Prepared> {
        loop {
            let capacity = arena.capacity();
            if !arena.reserve(capacity) {
                return None;
            }
            let usable = capacity.checked_sub(receipt_slots(self.layout.kind))?;
            match list::view(
                &self.snapshot,
                &self.layout,
                rows,
                n,
                &mut arena.slice()[..usize::from(usable)],
                &mut self.next,
                &mut self.hits,
            ) {
                Ok(ready) => return Some(ready),
                Err(xp_ui::scene::Error::Capacity) if arena.reserve(capacity.checked_add(16)?) => {}
                Err(_) => return None,
            }
        }
    }
}
