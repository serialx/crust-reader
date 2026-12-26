use super::{
    abi, app,
    clippings::{record::Record, Store},
    clippings_native::Native,
    clippings_service::{Gate, Phase, Service},
    sync::ModelCell,
};

#[cfg_attr(
    all(feature = "app-test", not(feature = "clipping-test")),
    path = "../../../../../../test/notes/legacy/transfer.rs"
)]
#[cfg_attr(
    any(not(feature = "app-test"), feature = "clipping-test"),
    path = "transfer.rs"
)]
pub(super) mod transfer;

// The supported firmware targets are C3 and S3 (scripts/build_rust.py).
#[cfg(target_arch = "xtensa")]
pub(super) type NativeStore = Store<Native, 64>;
#[cfg(not(target_arch = "xtensa"))]
pub(super) type NativeStore = Store<Native, 16>;
pub(super) type ClippingService = Service<NativeStore, ModelCell<Phase>>;

// ModelCell uses the app's paired critical-section callbacks around its phase.
unsafe impl Gate for ModelCell<Phase> {
    fn with<R>(&self, action: impl FnOnce(&mut Phase) -> R) -> R {
        ModelCell::with(self, action)
    }
}

pub(super) fn with<R>(action: impl FnOnce(&mut NativeStore) -> R) -> Option<R> {
    let app = app()?;
    let mut operation = app.clippings.operation()?;
    // True means this task owns the mutex, not merely that it is busy. The caller
    // retains that guard; keep the operation lease and release only our own guard.
    // The query retires after the last P18 facade consumer.
    let _guard = if unsafe { (app.runtime.render_owned_by_current_task_retire_p18)() } != 0 {
        None
    } else {
        Some(super::RenderGuard {
            token: unsafe { (app.runtime.render_lock)() },
            runtime: app.runtime,
        })
    };
    Some(operation.update(action))
}

fn metadata<R>(action: impl FnOnce(&NativeStore) -> R) -> Option<R> {
    app()?.clippings.read(action)
}

pub(super) fn storage<R>(action: impl FnOnce(&NativeStore) -> R) -> Option<R> {
    Some(app()?.clippings.operation()?.read(action))
}

#[cfg(feature = "app-test")]
include!("../../../../../../test/notes/legacy/facade.rs");

#[inline(never)]
pub(crate) fn move_web_book(from: &[u8], to: &[u8]) -> bool {
    // The standalone HTTP and DAV transcript tests supply a scripted book store.
    #[cfg(feature = "app-test")]
    if app().is_none() {
        unsafe extern "C" {
            fn xp_test_web_move(from: *const u8, len: usize, to: *const u8, size: usize) -> bool;
        }
        // The test store borrows both paths only for this call.
        return unsafe { xp_test_web_move(from.as_ptr(), from.len(), to.as_ptr(), to.len()) };
    }
    storage(|store| store.move_book_with_state(from, to)).unwrap_or(false)
}

#[no_mangle]
unsafe extern "C" fn xp_clippings_p17_p18_delete_for_path(path: abi::Text, kind: abi::Text) -> u8 {
    let (Some(path), Some(kind)) = (unsafe { path.bytes() }, unsafe { kind.bytes() }) else {
        return 0;
    };
    storage(|store| store.delete_for_path(path, kind)).unwrap_or(false) as u8
}
