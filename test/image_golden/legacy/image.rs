// SAFETY(unsafe_code): the frozen C++ converters lend storage, callback records and decoded row spans.
use super::*;
use xp_core::image::{Config, Plan};

/// # Safety
/// Storage is aligned writable XpImageStorage and uninitialized. Other pointers
/// are valid, disjoint records. Callback context outlives destroy and callbacks
/// do not reenter. The target callback lends valid exclusively writable bytes.
#[no_mangle]
pub unsafe extern "C" fn xp_image_init(
    storage: *mut c_void,
    config: *const Config,
    width: i32,
    height: i32,
    progressive: bool,
    callbacks: *const Callbacks,
    plan: *mut Plan,
) -> bool {
    if storage.is_null() || config.is_null() || callbacks.is_null() || plan.is_null() {
        return false;
    }
    let mut callbacks = *callbacks;
    let Some(pipeline) = Pipeline::new(*config, width, height, progressive, &mut callbacks) else {
        return false;
    };
    *plan = pipeline.plan;
    ptr::write(
        storage.cast::<Context>(),
        Context {
            pipeline,
            callbacks,
        },
    );
    true
}
/// # Safety
/// Storage is a live exclusive initialized context, as for all context calls.
#[no_mangle]
pub unsafe extern "C" fn xp_image_prepare(storage: *mut c_void) -> bool {
    let context = &mut *storage.cast::<Context>();
    context.pipeline.prepare(&mut context.callbacks)
}
/// # Safety
/// Same live exclusive context contract as xp_image_prepare.
#[no_mangle]
pub unsafe extern "C" fn xp_image_cache_begin(storage: *mut c_void) -> bool {
    let c = &mut *storage.cast::<Context>();
    c.pipeline.start_cache(&mut c.callbacks)
}
/// # Safety
/// Row spans are readable and disjoint from context/target for this call.
#[no_mangle]
pub unsafe extern "C" fn xp_image_row(storage: *mut c_void, row: *const Row) -> bool {
    if storage.is_null() || row.is_null() {
        return false;
    }
    // SAFETY: the host reference lends a live context and readable row spans.
    unsafe { (&mut *storage.cast::<Context>()).push(&*row) }
}

/// # Safety
/// Context is live and exclusive; success points to disjoint writable storage.
#[no_mangle]
pub unsafe extern "C" fn xp_image_finish(storage: *mut c_void, success: *mut bool) -> bool {
    let c = &mut *storage.cast::<Context>();
    let cached = c.pipeline.finish(&mut c.callbacks);
    *success = c.pipeline.success();
    cached
}
/// # Safety
/// Context is live and exclusive. Invalidates it; call exactly once after init.
#[no_mangle]
pub unsafe extern "C" fn xp_image_destroy(storage: *mut c_void) {
    let c = &mut *storage.cast::<Context>();
    c.pipeline.abort(&mut c.callbacks);
    ptr::drop_in_place(c);
}
