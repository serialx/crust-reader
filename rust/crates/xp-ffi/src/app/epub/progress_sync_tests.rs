use super::*;

// The frozen UI effects oracle substitutes a scripted book, comparison and save.
// The section oracle below uses the shipping mapper and a cache-only ReaderBook.
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_koreader_sync(
    options: &Options,
    services: &Services,
    progress: &Progress,
    map: unsafe extern "C" fn(*mut c_void, &Progress, u8) -> u32,
    save: unsafe extern "C" fn(*mut c_void) -> u8,
) {
    koreader::sync(
        *options,
        *services,
        || unsafe { progress.upload.build(services.context, options) },
        |alternate| {
            (
                unsafe { map(services.context, progress, alternate.into()) },
                (),
            )
        },
        |()| unsafe { save(services.context) != 0 },
    );
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_koreader_saved(services: &Services, success: u8) {
    koreader::saved(services, success != 0);
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_koreader_resolve(
    progress: &Progress,
    context: *mut c_void,
    percentage: f32,
    alternate: u8,
    runtime: &'static Runtime,
    leaves: &'static XpEpubLeaves,
) -> u32 {
    unsafe {
        resolve(
            progress,
            context,
            percentage,
            alternate != 0,
            runtime,
            leaves,
        )
        .0
    }
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_koreader_save(
    services: &Services,
    cache: Span,
    position: &Position,
    leaves: &XpEpubLeaves,
) {
    koreader::saved(services, Commit::new(cache, position).save(leaves));
}

// Exercise the same source after the original reader has released its book.
#[no_mangle]
pub unsafe extern "C" fn xp_test_koreader_roundtrip(
    book: &ReaderBook,
    local: &Position,
    observe: unsafe extern "C" fn(Span, f32, &Position),
) {
    let saved = progress_mapping::save(&mut book.sync_source(), local).unwrap();
    let record = Record {
        path: Span::new(saved.xpath.bytes()),
        percentage: saved.percentage,
        ..unsafe { core::mem::zeroed() }
    };
    let remote = unsafe { book.map_record(local, &record) };
    unsafe { observe(record.path, record.percentage, &remote) };
}
