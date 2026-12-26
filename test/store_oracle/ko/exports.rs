// SAFETY(unsafe_code): Only the disposable candidate exports these three scalar and POD readers.
// The reader consumes these values in Rust. Only the host comparison
// needs a C entry to observe each one beside the native parent.
#[no_mangle]
pub extern "C" fn oracle_sync_options(pct: f32) -> xp_ui::koreader::Options {
    crate::sync::progress(pct)
}

#[no_mangle]
pub extern "C" fn oracle_sync_filename() -> bool {
    crate::sync::filename()
}

#[no_mangle]
pub extern "C" fn oracle_sync_sleep() -> bool {
    crate::sync::on_sleep()
}
