//! Real L8 callbacks for the catalog owner fixture. Neither an outbox nor
//! a live transport is installed in the Home test executable.
use super::*;
use crate::plugin::scan_oracle::{xp_plugin_subscriptions, Subscriptions};

pub(crate) fn subscriptions() -> u8 {
    unsafe extern "C" fn count(_: Context) -> usize {
        1
    }
    unsafe extern "C" fn device(_: Context, _: usize) -> bool {
        true
    }
    unsafe extern "C" fn name(_: Context, _: usize) -> Span {
        Span::new(b"fixture")
    }
    unsafe extern "C" fn dir(_: Context, _: usize) -> Span {
        Span::new(b"/plugins/fixture")
    }
    unsafe extern "C" fn read(_: Context, _: usize) -> Span {
        Span::new(br#"{"events":{"reader.open":{},"sleep.enter":{"connect":true}}}"#)
    }
    unsafe extern "C" fn release(_: Context) {}
    let ops = Subscriptions {
        ctx: null_mut(),
        count,
        device,
        name,
        dir,
        read,
        release,
        diagnostic: None,
    };
    let mut table = [EMPTY_SUB; MAX_EVENT_PLUGINS];
    unsafe {
        xp_plugin_subscriptions(&mut table, &ops);
        xp_plugin_mask(&table, Span::new(b"fixture"))
    }
}

// No token file is configured. Exercise the initial request and the
// no-password retry refusal through the original Rust credential owner.
pub(crate) fn tokenless(previous: Option<i32>) -> bool {
    unsafe extern "C" fn empty(_: *const c_void) -> Span {
        Span::new(b"")
    }
    unsafe extern "C" fn read(_: *const c_void, _: Context) -> Span {
        unreachable!()
    }
    unsafe extern "C" fn scratch(_: Context, _: usize) -> *mut u8 {
        unreachable!()
    }
    unsafe extern "C" fn denied(_: *const c_void) {
        unreachable!()
    }
    unsafe extern "C" fn release(_: Context) {
        unreachable!()
    }
    unsafe extern "C" fn append(_: Context, _: *const u8, _: usize) {
        unreachable!()
    }
    unsafe extern "C" fn number(_: Context, _: i64) {
        unreachable!()
    }
    unsafe extern "C" fn write(_: *const c_void, _: Span) -> usize {
        unreachable!()
    }
    unsafe extern "C" fn clear(ctx: Context, token: bool) {
        (*ctx.cast::<Vec<bool>>()).push(token)
    }
    unsafe extern "C" fn fields(_: Context, _: bool, _: usize) -> Context {
        unreachable!()
    }
    unsafe extern "C" fn field(_: Context, _: bool) -> Context {
        unreachable!()
    }
    unsafe extern "C" fn prepare(_: Context, _: Context, _: *mut Transport) -> bool {
        unreachable!()
    }
    unsafe extern "C" fn close(_: Context, _: Context) {
        unreachable!()
    }
    let files = Files {
        view: empty,
        scratch,
        release,
        denied,
        append,
        number,
        write,
    };
    let input = Inputs {
        files: &files,
        buffer: null_mut(),
        token_file: null(),
        token_path: Span::new(b""),
        config_file: null(),
        token: null_mut(),
    };
    let mut cleared = Vec::<bool>::new();
    let auth = CatalogAuth {
        ctx: core::ptr::from_mut(&mut cleared).cast(),
        minted: null_mut(),
        read,
        clear,
        fields,
        field,
        prepare,
        release: close,
        adopt: release,
    };
    let ok = unsafe {
        xp_plugin_catalog_credentials(
            &input,
            &auth,
            false,
            previous.as_ref().map_or(null(), core::ptr::from_ref),
        )
    };
    assert_eq!(
        cleared.as_slice(),
        if previous.is_none() {
            &[false, true][..]
        } else {
            &[]
        }
    );
    ok
}
