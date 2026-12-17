use super::{abi::XpEpubLeaves, app_abi, book_owner::log};
use crate::settings::{self as records, recent, wire::OutputSink, PersistOps, State};
use core::{mem::MaybeUninit, ptr};

pub(super) unsafe fn save_state(leaves: &XpEpubLeaves) {
    let mut storage = MaybeUninit::<[usize; 12]>::uninit();
    let mut sink = MaybeUninit::<OutputSink>::uninit();
    let mut file = MaybeUninit::<PersistOps>::uninit();
    let mut state = MaybeUninit::<State>::uninit();
    unsafe {
        (leaves.store_document)(
            0,
            storage.as_mut_ptr().cast(),
            sink.as_mut_ptr(),
            file.as_mut_ptr(),
            state.as_mut_ptr(),
        )
    };
    let ok = unsafe {
        let finished = sink.assume_init_ref().write(|json| {
            records::xp_store_state_save(state.as_ptr(), json);
        });
        file.assume_init_ref().save(|| finished)
    };
    if !ok {
        log::with_tail(
            leaves,
            1,
            b"PERSIST",
            format_args!("Failed to write "),
            &[b"/.crosspoint/state.json"],
        );
    }
    unsafe {
        (leaves.store_document)(
            1,
            storage.as_mut_ptr().cast(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
}

pub(super) unsafe fn add(
    _leaves: &XpEpubLeaves,
    _resources: &app_abi::Resources,
    value: &app_abi::Book,
) {
    recent::add(
        [value.path, value.title, value.author, value.cover]
            .map(|t| unsafe { t.bytes().unwrap_or_default() }),
    );
}
pub(super) unsafe fn remove(_leaves: &XpEpubLeaves, path: app_abi::Text) -> bool {
    recent::remove(unsafe { path.bytes().unwrap_or_default() })
}
pub(super) unsafe fn update_path(
    _leaves: &XpEpubLeaves,
    from: app_abi::Text,
    to: app_abi::Text,
    old_cache: app_abi::Text,
    new_cache: app_abi::Text,
) {
    unsafe {
        recent::update_path(
            from.bytes().unwrap_or_default(),
            to.bytes().unwrap_or_default(),
            old_cache.bytes().unwrap_or_default(),
            new_cache.bytes().unwrap_or_default(),
        )
    }
}
