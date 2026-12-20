//! Resolve one unpublished book. Only its owned bitmap path escapes to the painter.
use super::{app_abi, load, Text, XpEpubLeaves};
use crate::app::{epub::session_book, home_books};
use core::{ffi::c_void, ptr::NonNull};
pub(in crate::app) use load::SleepCover;
use xp_core::book::cache_key;

#[derive(Clone, Copy)]
pub(in crate::app) enum Failure {
    Unavailable,
    Load,
    Conversion,
}

/// # Safety
/// The loan must own the exclusive source-cover context for the already resolved
/// paths. Its destructor closes the context without looking the identity up again.
pub(in crate::app) unsafe trait Codec {
    fn object(&mut self) -> NonNull<c_void>;
}

#[inline(never)]
pub(in crate::app) fn lookup<C: Codec>(
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    now: unsafe extern "C" fn() -> u32,
    path: &Text,
    mut cover: SleepCover,
    gray_tag: &[u8],
    open: impl FnOnce(&Text, &Text) -> Option<C>,
) -> Result<Text, Failure> {
    let mut output = Text::default();
    match home_books::book_kind(path.bytes()) {
        Some(app_abi::BOOK_XTC) => {
            let hash = unsafe { (leaves.native_path_hash)(path.wire()) };
            let mut key = [0; cache_key::MAX_LEN];
            let mut cache = Text::default();
            cache
                .assign_parts(&[b"/.crosspoint", cache_key::key(hash, true, &mut key)])
                .map_err(|_| Failure::Load)?;
            let mut book = home_books::Xtc::open(resources, path.bytes()).ok_or(Failure::Load)?;
            if !home_books::generate_sleep_cover(&mut book, &cache) {
                return Err(Failure::Conversion);
            }
            output
                .assign_parts(&[cache.bytes(), b"/cover.bmp"])
                .map_err(|_| Failure::Conversion)?;
        }
        Some(app_abi::BOOK_REFLOWABLE) => {
            let cache =
                session_book::find_cache_path(path, leaves, resources).ok_or(Failure::Load)?;
            let mut book = open(path, &cache).ok_or(Failure::Load)?;
            // The loader holds protection through conversion and releases it before book.bin.
            let loaded = unsafe {
                load::sleep_book_load(
                    resources,
                    leaves,
                    now,
                    path.wire(),
                    cache.wire(),
                    book.object().as_ptr(),
                    &mut cover,
                )
            };
            if !loaded {
                return Err(Failure::Load);
            }
            if !cover.generated {
                return Err(Failure::Conversion);
            }
            output
                .assign_parts(&[
                    cache.bytes(),
                    if cover.original {
                        b"/cover_original"
                    } else {
                        b"/cover_legacy_v2"
                    },
                    if cover.original { gray_tag } else { b"" },
                    if cover.cropped { b"_crop" } else { b"" },
                    b".bmp",
                ])
                .map_err(|_| Failure::Conversion)?;
        }
        _ => return Err(Failure::Unavailable),
    }
    Ok(output)
}

#[cfg(feature = "chapter-test")]
#[path = "../test_support/sleep_lookup.rs"]
mod oracle;
