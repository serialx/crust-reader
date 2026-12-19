//! RenderLock is held through preparation, hit publication and display transfer.
//! The command tail remains available for sleep until the next draw or exit.
use super::*;
use crate::app::epub::option_popup;
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
use crate::app::scene;
use crate::app::{epub::manual_sync::paint::metrics, settings::painted::Frame as SharedFrame};
use xp_ui::runtime::Publication;

pub(super) type Frame = SharedFrame;

impl Editor {
    pub(super) fn forget(&self) {
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        unsafe {
            let arena = &*self.commands.get();
            scene::forget_command_source((arena.pointer(), arena.capacity().into()));
        }
    }
    #[inline(never)]
    pub(super) fn render_section(&self) {
        if !self.ready.load(Ordering::Acquire) {
            return;
        }
        unsafe {
            if (self.app.epub.popup_active)(self.popup) != 0 {
                #[cfg(all(feature = "display-uc8253", target_os = "none"))]
                let source = {
                    let source = option_popup::current_source();
                    let arena = &*self.commands.get();
                    let start = arena.pointer().cast_const();
                    if source >= start.cast()
                        && source < start.wrapping_add(arena.capacity().into()).cast()
                    {
                        source
                    } else {
                        ptr::null()
                    }
                };
                #[cfg(not(all(feature = "display-uc8253", target_os = "none")))]
                let source = ptr::null();
                #[cfg(not(feature = "band-only"))]
                if self.redraw.swap(false, Ordering::AcqRel) {
                    self.forget();
                    if !metrics(self.app, false, || self.build(false)) {
                        return;
                    }
                }
                option_popup::popup(self.app.resources, self.popup, source);
                return;
            }
        }
        self.forget();
        if !unsafe { metrics(self.app, true, || self.build(true)) } {
            self.model.with(|m| m.reject(cfg!(feature = "band-only")));
        }
    }
    #[inline(never)]
    unsafe fn build(&self, refresh: bool) -> bool {
        let bank = &*self.bank.get();
        let n = bank.count();
        if n == 0 {
            return false;
        }
        let frame = &mut *self.frame.get();
        frame.snapshot = self.model.with(|m| m.state);
        let paint = &mut *bank.paint.get();
        bank.sample(paint, &self.host(), &self.facts, self.section, self.group);
        let select = bank.select_label(frame.snapshot.selected);
        let kind = SECTION;
        let Some(prepared) = frame.prepare(
            self.app,
            &mut paint.list,
            &mut *self.commands.get(),
            kind,
            select,
        ) else {
            return false;
        };
        let current = self.model.with(|m| {
            m.publish(&frame.next, frame.snapshot.pending_scroll, frame.hits)
                == Publication::Current
        });
        if !current {
            self.app.request(false)
        }
        prepared.finish(self.app, refresh);
        true
    }
}
