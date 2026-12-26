use super::super::{LoadError, ReaderBook};
use super::*;

#[no_mangle]
pub extern "C" fn xp_app_test_content_bytes() -> usize {
    size_of::<Book>()
}

// Test-only entry into the shipping gate; the regular app-test archive keeps its
// historical facade oracle. Production never enables chapter-test.
#[no_mangle]
pub unsafe extern "C" fn xp_app_test_protection_open(
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    path: app_abi::Text,
    error_sink: app_abi::TextSink,
    context: *mut c_void,
) -> *mut c_void {
    let path = Text::copy(unsafe { path.bytes().unwrap() }).unwrap();
    match Protection::open(resources, leaves, &path) {
        Ok(Protection::Plain) => ptr::null_mut(),
        Ok(Protection::Encrypted(loan)) => super::super::Box::into_raw(loan.book).cast(),
        Err(value) => {
            let message = match &value {
                OpenError::OutOfMemory => b"out of memory".as_slice(),
                OpenError::Message(text) => text.bytes(),
            };
            unsafe {
                error_sink(context, app_abi::Text::from_bytes(message));
            }
            ptr::null_mut()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn xp_app_test_protection_stream(
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    handle: *mut c_void,
    path: app_abi::Text,
    sink: Sink,
    context: *mut c_void,
    shortage: *mut bool,
) -> bool {
    let loan = core::mem::ManuallyDrop::new(ProtectionLoan {
        // SAFETY: test open transferred this box. ManuallyDrop leaves ownership with the caller.
        book: unsafe { super::super::Box::from_raw(handle.cast()) },
        leaves,
    });
    let mut scratch = super::super::ChapterScratch::default();
    let ok = unsafe {
        stream(
            &loan,
            resources,
            path.bytes().unwrap(),
            sink,
            context,
            Some(&mut scratch),
        )
    };
    unsafe { shortage.write(scratch.memory_failure) };
    ok
}

#[no_mangle]
pub unsafe extern "C" fn xp_app_test_protection_key_wiped() -> bool {
    let mut storage = MaybeUninit::new(Key([0xa5; 32]));
    let address = storage.as_mut_ptr();
    unsafe { ptr::drop_in_place(address) };
    (0..32).all(|index| unsafe { ptr::read_volatile(address.cast::<u8>().add(index)) == 0 })
}

// Full reader load proves that a usable cache cannot bypass the protection gate.
#[no_mangle]
pub unsafe extern "C" fn xp_app_test_protection_load(
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    path: app_abi::Text,
    cache: app_abi::Text,
    error_sink: app_abi::TextSink,
    context: *mut c_void,
) -> bool {
    let mut path = Text::copy(unsafe { path.bytes().unwrap() }).unwrap();
    let cache = Text::copy(unsafe { cache.bytes().unwrap() }).unwrap();
    unsafe extern "C" fn now() -> u32 {
        0
    }
    match ReaderBook::load(&mut path, cache, resources, leaves, now, false, true) {
        Ok(_) => true,
        Err(LoadError::Protection(error)) => {
            let message = match &error {
                OpenError::OutOfMemory => b"out of memory".as_slice(),
                OpenError::Message(text) => text.bytes(),
            };
            unsafe {
                error_sink(context, app_abi::Text::from_bytes(message));
            }
            false
        }
        Err(_) => false,
    }
}

#[no_mangle]
pub unsafe extern "C" fn xp_app_test_home_cover(
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    path: app_abi::Text,
    cache: app_abi::Text,
    cached: *mut bool,
    sink: Sink,
    context: *mut c_void,
) -> bool {
    use crate::app::home_books::ThumbnailResult;
    let path = Text::copy(unsafe { path.bytes().unwrap() }).unwrap();
    let cache = Text::copy(unsafe { cache.bytes().unwrap() }).unwrap();
    unsafe extern "C" fn now() -> u32 {
        panic!("Home must not start cache indexing")
    }
    let mut cover = super::super::HomeCover::load(&path, &cache, resources, leaves, now);
    unsafe { cached.write(cover.href.is_some()) };
    let Some(loan) = cover.protection.as_ref() else {
        return false;
    };
    let handle = NonNull::from(loan.book.as_ref());
    if cover.href.as_deref() == Some(b"OPS/cover.jpg") {
        // The fake decoder runs out of memory. Only band mode requests a retry.
        for expected in [ThumbnailResult::OutOfMemory, ThumbnailResult::Failed] {
            let result =
                unsafe { cover.generate(&path, resources, context, 240, leaves, now, None) };
            assert!(result == expected);
            assert_eq!(
                NonNull::from(cover.protection.as_ref().unwrap().book.as_ref()),
                handle
            );
        }
    } else {
        assert!(cover.href.as_ref().is_none_or(|href| href.is_empty()));
        for _ in 0..2 {
            assert!(unsafe { stream(loan, resources, b"OPS/chapter.xhtml", sink, context, None) });
        }
    }
    true
}

#[no_mangle]
pub unsafe extern "C" fn xp_app_test_sleep_cover(
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    path: app_abi::Text,
    cache: app_abi::Text,
    context: *mut c_void,
    output: &mut super::super::load::SleepCover,
) -> bool {
    unsafe extern "C" fn now() -> u32 {
        0
    }
    unsafe {
        super::super::load::sleep_book_load(resources, leaves, now, path, cache, context, output)
    }
}
