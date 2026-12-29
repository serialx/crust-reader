//! RenderLock is held through preparation, hit publication and display transfer.
//! The command tail remains available for sleep until the next draw or exit.
use super::*;
#[cfg(all(feature = "display-uc8253", crust_shipping))]
use crate::app::scene;
use crate::app::scene::list_host::bank::Sealed;
use crate::app::{epub::manual_sync::paint::metrics, settings::painted::Frame as SharedFrame};
use xp_core::i18n::ids::STR_SELECT;
use xp_ui::runtime::Publication;

pub(super) type Frame = SharedFrame;

impl Editor {
    pub(super) fn forget(&self) {
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        scene::shown_list::withdraw(self.commands.get());
    }
    #[inline(never)]
    pub(in crate::app) fn render(&self) {
        self.forget();
        if !unsafe { metrics(self.app, true, || self.build()) } {
            self.model.with(|m| {
                if cfg!(feature = "band-only") {
                    m.gate.reject_until_input()
                } else {
                    m.gate.reject()
                }
                m.ready = false;
                m.state.active = -1;
                m.state.pending_scroll = 0;
                m.state.last_repeat = 0;
                m.state.navigation_revision = m.state.navigation_revision.wrapping_add(1);
            });
        }
    }
    #[inline(never)]
    unsafe fn build(&self) -> bool {
        let n = (*self.bank.get()).list.count;
        if n == 0 {
            return false;
        }
        let frame = &mut *self.frame.get();
        frame.snapshot = self.model.with(|m| m.state);
        let bank = &mut *self.bank.get();
        let (kind, select) = (BLE, STR_SELECT);
        let Some(prepared) = frame.prepare(
            self.app,
            Sealed::seal(
                &bank.rows,
                &mut bank.list,
                (&bank.peers, &bank.message, &bank.mapping),
            ),
            &mut *self.commands.get(),
            kind,
            select,
        ) else {
            return false;
        };
        let current = self.model.with(|m| {
            m.ready = m
                .gate
                .publish(m.state.navigation_revision == frame.next.navigation_revision)
                == Publication::Current;
            if m.ready {
                m.state.publish(&frame.next, frame.snapshot.pending_scroll);
                m.hits = frame.hits;
            }
            m.ready
        });
        if !current {
            self.app.request(false)
        }
        prepared.finish(self.app, true);
        true
    }
}
