// SAFETY(unsafe_code): The host visitor uses the borrowed bank synchronously while the renderer holds its lock and releases it after replay.
// The renderer consumes a borrowed bank. Keep the real Rust replay and drop
// order, replacing the list painter alone with the synchronous test visitor.
use std::mem::MaybeUninit;
use xp_ui::ffi::Buffer;
type Raw = *mut core::ffi::c_void;
type Use = unsafe extern "C" fn(Raw, Raw, *const Buffer) -> bool;
struct Lock(Raw);
extern "C" {
    fn xp_update_lock(canvas: Raw);
    fn xp_update_unlock(canvas: Raw);
    fn xp_update_unlend(canvas: Raw);
    fn xp_update_loan(canvas: Raw, bank: *mut Buffer, replay: bool) -> Raw;
}
unsafe fn deliver(
    canvas: Raw,
    record: Raw,
    bank: MaybeUninit<Buffer>,
    visit: Use,
    _: Raw,
    _: Raw,
    _: bool,
) -> bool {
    !record.is_null() && visit(canvas, record, bank.as_ptr())
}
