use super::*;

struct Loan {
    raw: NonNull<c_void>,
    release: unsafe extern "C" fn(*mut c_void),
}
unsafe impl Codec for Loan {
    fn object(&mut self) -> NonNull<c_void> {
        self.raw
    }
}
impl Drop for Loan {
    fn drop(&mut self) {
        unsafe { (self.release)(self.raw.as_ptr()) }
    }
}

/// # Safety
/// The oracle supplies an exclusive codec context and synchronous path sink.
#[no_mangle]
pub unsafe extern "C" fn xp_app_test_sleep_lookup(
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    path: app_abi::Text,
    cover: &load::SleepCover,
    open: unsafe extern "C" fn(app_abi::Text, app_abi::Text) -> *mut c_void,
    release: unsafe extern "C" fn(*mut c_void),
    sink: app_abi::TextSink,
) -> u8 {
    unsafe extern "C" fn now() -> u32 {
        0
    }
    let path = Text::copy(unsafe { path.bytes().unwrap() }).unwrap();
    let request = load::SleepCover {
        cropped: cover.cropped,
        original: cover.original,
        generated: false,
    };
    match lookup(
        resources,
        leaves,
        now,
        &path,
        request,
        b"_lv004488ff",
        |path, cache| {
            Some(Loan {
                raw: NonNull::new(unsafe { open(path.wire(), cache.wire()) })?,
                release,
            })
        },
    ) {
        Ok(output) => {
            unsafe { sink(core::ptr::null_mut(), output.wire()) };
            0
        }
        Err(Failure::Unavailable) => 1,
        Err(Failure::Load) => 2,
        Err(Failure::Conversion) => 3,
    }
}
