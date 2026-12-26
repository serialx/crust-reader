// SAFETY(unsafe_code): The host lends resources, leaves and sinks for each synchronous reader case.
use super::super::{LoadError, ReaderBook};
use super::*;

#[repr(C)]
pub struct ReadResult {
    book_bytes: usize,
    opened: bool,
    streamed: bool,
}

// With a cache, exercise the complete reader. Without one, open and stream
// directly to the same oracle, keeping ownership entirely on this side.
#[no_mangle]
pub unsafe extern "C" fn xp_app_test_protection_read(
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    path: app_abi::Text,
    cache: app_abi::Text,
    error_sink: app_abi::TextSink,
    sink: Sink,
    context: *mut c_void,
) -> ReadResult {
    let mut result = ReadResult {
        book_bytes: size_of::<Book>(),
        opened: false,
        streamed: false,
    };
    // SAFETY: the host owns both path strings for this call.
    let (path, cache) = unsafe { (path.bytes(), cache.bytes()) };
    let mut path = Text::copy(path.unwrap()).unwrap();
    let error = if let Some(cache) = cache.filter(|v| !v.is_empty()) {
        let cache = Text::copy(cache).unwrap();
        match ReaderBook::load(&mut path, cache, resources, leaves, now, false, true) {
            Ok(_) => {
                result.opened = true;
                return result;
            }
            Err(LoadError::Protection(error)) => error,
            Err(_) => return result,
        }
    } else {
        match Protection::open(resources, leaves, &path) {
            Ok(Protection::Plain) => return result,
            Ok(Protection::Encrypted(loan)) => {
                let entry = b"OPS/chapter.xhtml";
                assert!(loan.book.encrypted(entry) && loan.book.size(entry) > 0);
                let mut scratch = super::super::ChapterScratch::default();
                result.opened = true;
                // SAFETY: the test lends the sink and context throughout the synchronous read.
                result.streamed =
                    unsafe { stream(&loan, resources, entry, sink, context, Some(&mut scratch)) };
                assert!(!scratch.memory_failure);
                return result;
            }
            Err(error) => error,
        }
    };
    let message = match &error {
        OpenError::ScanMemory | OpenError::OutOfMemory => b"out of memory".as_slice(),
        OpenError::Message(text) => text.bytes(),
    };
    // SAFETY: the host copies the message within this call.
    unsafe { error_sink(context, app_abi::Text::from_bytes(message)) };
    result
}

extern "C" fn now() -> u32 {
    0
}

fn check_wipe() {
    let mut storage = MaybeUninit::new(Key([0xa5; 32]));
    let address = storage.as_mut_ptr();
    // SAFETY: drop the initialized key once. Its byte storage remains live for inspection.
    unsafe { ptr::drop_in_place(address) };
    // SAFETY: the destructor initialized all 32 bytes and the storage has not moved.
    assert!((0..32).all(|i| unsafe { ptr::read_volatile(address.cast::<u8>().add(i)) == 0 }));
}

#[no_mangle]
pub unsafe extern "C" fn xp_app_test_protection_cover(
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    path: app_abi::Text,
    cache: app_abi::Text,
    cached: Option<&mut bool>,
    sink: Option<Sink>,
    context: *mut c_void,
    sleep: Option<&mut super::super::load::SleepCover>,
) -> bool {
    check_wipe();
    if let Some(output) = sleep {
        // SAFETY: the host lends the paths, converter and sleep settings through return.
        return unsafe {
            super::super::load::sleep_book_load(
                resources, leaves, now, path, cache, context, output,
            )
        };
    }
    let sink = sink.unwrap();
    use crate::app::home_books::ThumbnailResult;
    // SAFETY: the host lends both paths during this call.
    let (path, cache) = unsafe { (path.bytes(), cache.bytes()) };
    let path = Text::copy(path.unwrap()).unwrap();
    let cache = Text::copy(cache.unwrap()).unwrap();
    extern "C" fn home_now() -> u32 {
        panic!("Home must not start cache indexing")
    }
    let mut cover = super::super::HomeCover::load(&path, &cache, resources, leaves, home_now);
    *cached.unwrap() = cover.href.is_some();
    let Some(loan) = cover.protection.as_ref() else {
        return false;
    };
    let handle = NonNull::from(loan.book.as_ref());
    if cover.href.as_deref() == Some(b"OPS/cover.jpg") {
        // The fake decoder runs out of memory. Only band mode requests a retry.
        for expected in [ThumbnailResult::OutOfMemory, ThumbnailResult::Failed] {
            let result =
                unsafe { cover.generate(&path, resources, context, 240, leaves, home_now, None) };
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

// Each independent fixture starts at first use, including the native oracle.
#[no_mangle]
pub extern "C" fn xp_test_reset_device_cache() {
    crate::hal::secret::with_cache(|bytes, loaded| {
        *bytes = [0; 32];
        *loaded = false;
    });
}
