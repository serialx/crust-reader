// SAFETY(unsafe_code): The Home book owns its path. Native card calls borrow terminated stack storage synchronously.
use super::{abi, Text};
use crate::app::{app, epub::book_owner::log};
use core::{convert::Infallible, ffi::c_void, ptr::NonNull};
use xp_core::book::cache_key::{self, DIRECTORY_MAX};

#[repr(C)]
#[derive(Default)]
struct HomeIdentity {
    hash: u64,
    size: u64,
    modified: u32,
    identified: bool,
}

extern "C" {
    fn xp_home_epub(path: abi::Text, identity: &mut HomeIdentity) -> *mut c_void;
    fn xp_home_cache(object: NonNull<c_void>, cache: *const u8);
}

pub(super) fn open(services: &abi::Resources, path: &Text) -> Option<NonNull<c_void>> {
    let leaves = app()?.epub;
    let mut id = HomeIdentity::default();
    // SAFETY: reserve before any card access. The constructor copies path, fills id
    // and closes the source before returning. Only Book may release the result.
    let book = NonNull::new(unsafe { xp_home_epub(path.wire(), &mut id) })?;
    let mut current = [0; DIRECTORY_MAX + 1];
    let mut legacy = [0; DIRECTORY_MAX + 1];
    let current = cache_key::directory(id.hash, Some((id.size, id.modified)), &mut current);
    let legacy = cache_key::directory(id.hash, None, &mut legacy);
    // SAFETY: all three names include a final NUL and stay live through each call.
    let exists =
        |name: &[u8]| unsafe { (services.path_exists)(abi::Text::from_terminated(name)) != 0 };
    let Ok(selected) = cache_key::use_current(
        current,
        legacy,
        id.identified,
        exists,
        |path| {
            const SUFFIX: &[u8] = b"/sections\0";
            let mut storage = [0; DIRECTORY_MAX + SUFFIX.len()];
            let end = path.len() - 1;
            storage[..end].copy_from_slice(&path[..end]);
            storage[end..end + SUFFIX.len()].copy_from_slice(SUFFIX);
            let sections = &storage[..end + SUFFIX.len()];
            let name = abi::Text::from_terminated(sections);
            // SAFETY: removal consumes the terminated path synchronously.
            let cleared = !exists(sections) || unsafe { (leaves.path_remove_tree)(name) != 0 };
            if !cleared {
                log::with_tail(
                    leaves,
                    1,
                    b"EBP",
                    format_args!("Failed to clear old sections: "),
                    &[&sections[..name.len]],
                );
            }
            Ok::<_, Infallible>(cleared)
        },
        |from, to| {
            let old = abi::Text::from_terminated(from);
            let new = abi::Text::from_terminated(to);
            // SAFETY: neither path is retained by the card.
            let moved = unsafe { (leaves.path_rename)(old, new) != 0 };
            let names = [&from[..old.len], b" -> ", &to[..new.len]];
            if moved {
                log::with_tail(leaves, 2, b"EBP", format_args!("Moved cache "), &names);
            } else {
                log::with_tail(
                    leaves,
                    1,
                    b"EBP",
                    format_args!("Failed to move cache "),
                    &names,
                );
            }
            moved
        },
    );
    let cache = if selected { current } else { legacy };
    // SAFETY: the exclusive reflowable book copies the terminated name before return.
    unsafe { xp_home_cache(book, cache.as_ptr()) };
    Some(book)
}
