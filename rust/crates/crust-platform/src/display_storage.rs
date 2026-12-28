//! A displayed Settings source outlives the scan that prepared it.
//! Device slots count 32-byte commands even on a wider host.
#![forbid(unsafe_code)]
use core::alloc::Layout;

/// The opaque C++ popup and preview, constructed and destroyed by TextSettingsStorage.
#[cfg(target_pointer_width = "32")]
pub type TextStorage = [u32; 188];
#[cfg(target_pointer_width = "64")]
pub type TextStorage = [u64; 100];

/// Text publishes its hits before lending the same address to a replay record.
#[repr(C)]
#[cfg_attr(target_pointer_width = "64", repr(align(8)))]
pub struct Published<T>(pub core::mem::MaybeUninit<T>);

/// Return the allocation and the offset of its section receipt. The wide
/// tail is outside the logical command count and cannot admit a longer list.
pub fn list<C, R, const SLOTS: usize>(commands: Layout) -> (Layout, usize) {
    #[cfg(target_pointer_width = "32")]
    {
        const {
            assert!(size_of::<R>() <= SLOTS * size_of::<C>());
            assert!(align_of::<R>() <= align_of::<C>());
        }
        (
            commands,
            commands.size().saturating_sub(SLOTS * size_of::<C>()),
        )
    }
    #[cfg(target_pointer_width = "64")]
    {
        commands
            .extend(Layout::new::<R>())
            .expect("bounded command arena")
    }
}

/// The root always admits a receipt at three free commands. Its cached
/// title, when present, follows the complete native receipt.
pub fn root_spare<C, Menu, R>(logical: usize) -> usize {
    const {
        assert!(size_of::<C>().is_multiple_of(align_of::<Menu>()));
        assert!(align_of::<Menu>() <= align_of::<C>() || align_of::<Menu>() <= align_of::<R>());
        let slots = size_of::<Menu>().div_ceil(size_of::<C>());
        assert!(slots >= 3);
        assert!((slots - 3) * size_of::<C>() <= size_of::<R>());
    }
    logical + (size_of::<Menu>().div_ceil(size_of::<C>()) - 3)
}

/// Immutable built-in translations live in one image. Encode their relative
/// addresses on the host, rejecting an out-of-range offset before a cache hit.
pub fn translation_key(address: usize) -> u32 {
    #[cfg(target_pointer_width = "32")]
    {
        address as u32
    }
    #[cfg(target_pointer_width = "64")]
    {
        static BASE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let base = *BASE.get_or_init(|| address);
        u32::try_from(address as i128 - base as i128 + (1i128 << 31))
            .ok()
            .filter(|key| *key != 0)
            .expect("translation outside image")
    }
}
