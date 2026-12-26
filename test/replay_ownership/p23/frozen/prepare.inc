extern "C" { fn xp_native_viewer_prepare(operation: usize, operands: Raw) -> bool; }
#[repr(usize)]
pub(super) enum Prepare {
    Capture,
    Compose,
    Lend,
    Show,
    Drop,
}
pub(super) unsafe fn prepare(op: Prepare, args: Raw) -> bool {
    xp_native_viewer_prepare(op as usize, args)
}
