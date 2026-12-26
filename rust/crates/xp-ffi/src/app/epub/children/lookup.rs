#![allow(unsafe_code)]
use super::{
    definition_owned::DefinitionOwner as Definition, selection_owned::LookupData,
    selection_physical::Physical,
};
use xp_ui::dictionary::popup;

pub(super) enum Attempt {
    Detail(Definition),
    Popup { allocation_failed: bool },
}

impl LookupData {
    /// Called on the loop task. `release_page` must exclude all render loans.
    pub(super) unsafe fn perform(
        &self,
        physical: &'static Physical,
        runtime: &'static crate::app::abi::Runtime,
        now: impl Fn() -> u32,
        release_page: impl FnOnce(),
    ) -> Attempt {
        self.model.with(|model| {
            model.state.pending = 0;
            model.state.message = popup::LOOKING;
            model.state.popup = 1;
        });
        if self.model.with(|model| !model.open_attempted) {
            let request = unsafe { (physical.lookup_open)(self.native.get()) };
            let opened = unsafe { crate::dictionary::xp_dictionary_open(&request) };
            let needs_index = opened
                && unsafe {
                    crate::dictionary::xp_dictionary_index(
                        &(physical.lookup_index)(self.native.get()),
                        false,
                    ) != 0
                };
            self.model.with(|model| {
                model.open_attempted = true;
                model.open_ok = opened;
                model.needs_index = needs_index;
            });
        }
        let (mut ok, needs_index) = self.model.with(|model| {
            model.state.message = if model.needs_index {
                popup::INDEXING
            } else {
                popup::LOOKING
            };
            (model.open_ok, model.needs_index)
        });
        // Native paints the busy popup before blocking on dictionary I/O.
        unsafe { (physical.wait_paint)() };
        let mut index_result = 0;
        if ok && needs_index {
            index_result = unsafe {
                crate::dictionary::xp_dictionary_index(
                    &(physical.lookup_index)(self.native.get()),
                    true,
                )
            };
            ok = index_result == 0;
            self.model.with(|model| model.needs_index = !ok);
        }
        let lookup_result = if ok {
            unsafe {
                crate::dictionary::xp_dictionary_lookup(&(physical.lookup_find)(self.native.get()))
            }
        } else {
            1
        };
        let found = lookup_result == 0;
        let outcome = if found {
            self.model.with(|model| model.state.popup = 0);
            release_page();
            if let Some(viewer) =
                unsafe { Definition::try_lookup(runtime, &physical.definition, self.native.get()) }
            {
                self.model.with(|model| model.awaiting_detail = true);
                Attempt::Detail(viewer)
            } else {
                self.definition_install_failed(now());
                Attempt::Popup {
                    allocation_failed: true,
                }
            }
        } else {
            let now = now();
            self.model.with(|model| {
                model
                    .state
                    .result(ok, index_result, lookup_result, false, now)
            });
            Attempt::Popup {
                allocation_failed: false,
            }
        };
        // Match the two native attempt-local strings' destruction, including OOM.
        unsafe { (physical.lookup_discard)(self.native.get()) };
        outcome
    }
}

impl LookupData {
    #[inline(never)]
    pub(super) unsafe fn activity_input(
        &self,
        parent: &crate::app::epub::EpubSession,
        now: u32,
    ) -> bool {
        let (pending, failed, expired_result) = self.model.with(|model| {
            (
                model.state.pending != 0,
                model.failed,
                model.state.expired_result(now),
            )
        });
        if failed {
            parent.request_update();
        }
        if pending {
            let attempt = unsafe {
                self.perform(
                    &parent.leaves.child_selection_physical,
                    parent.runtime,
                    || (parent.runtime.now_ms)(),
                    || {
                        let _access = parent.lock_resources();
                        self.release_page();
                        drop(_access);
                        #[cfg(target_os = "none")]
                        parent.record_vocabulary(self.native.get());
                    },
                )
            };
            match attempt {
                Attempt::Detail(viewer) => parent.push_definition(viewer),
                Attempt::Popup { allocation_failed } => {
                    if allocation_failed {
                        unsafe {
                            parent.leaves.log_line(
                                1,
                                crate::app::abi::Text::from_bytes(b"DICT"),
                                crate::app::abi::Text::from_bytes(b"OOM: definition activity"),
                            )
                        };
                    }
                    parent.request_update();
                }
            }
            return false;
        }
        if let Some(cancelled) = expired_result {
            unsafe {
                *self.result.get() =
                    Some(super::child_result::ReaderChildResult::LookupClosed { cancelled })
            };
        }
        expired_result.is_some()
    }

    pub(in crate::app) fn definition_install_failed(&self, now: u32) {
        self.model.with(|model| {
            model.awaiting_detail = false;
            model.state.popup = 3;
            model.state.message = popup::LOW_MEMORY;
            model.state.since = now;
        });
    }

    pub(in crate::app) unsafe fn definition_closed(&self, cancelled: bool) {
        self.model.with(|model| model.awaiting_detail = false);
        unsafe {
            *self.result.get() =
                Some(super::child_result::ReaderChildResult::LookupClosed { cancelled })
        };
    }
}
