// SAFETY(unsafe_code): Host-only adapters preserve the synchronous event ABI of the frozen fixtures.
use super::*;
#[repr(C)]
pub struct Ops {
    ctx: *mut c_void,
    call: unsafe extern "C" fn(*mut c_void, u32, u64) -> u64,
}
impl Ops {
    unsafe fn simple(&self, op: u32) -> u64 {
        (self.call)(self.ctx, op, 0)
    }
}
#[repr(u32)]
enum AppendOp {
    Open,
    Close,
    Remove,
    Size,
    Write,
    Truncate,
    Flush,
    OpenError,
    Cap,
    Short,
}
/// # Safety
/// The operation callback borrows one outbox and serialized line synchronously.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_append(ops: *const Ops, line_size: usize) {
    let s = &*ops;
    if s.simple(AppendOp::Open as u32) == 0 {
        s.simple(AppendOp::OpenError as u32);
        return;
    }
    // The original cap used fileSize; rollback uses the full 64-bit offset.
    if s.simple(AppendOp::Size as u32) as u32 > MAX_OUTBOX_BYTES as u32 {
        s.simple(AppendOp::Close as u32);
        s.simple(AppendOp::Remove as u32);
        if s.simple(AppendOp::Open as u32) == 0 {
            return;
        }
        s.simple(AppendOp::Cap as u32);
    }
    let before = s.simple(AppendOp::Size as u32);
    if s.simple(AppendOp::Write as u32) != line_size as u64 {
        s.simple(AppendOp::Short as u32);
        (s.call)(s.ctx, AppendOp::Truncate as u32, before);
    }
    s.simple(AppendOp::Flush as u32);
}
#[repr(C)]
pub struct Emit {
    pub(crate) ctx: *mut c_void,
    pub(crate) random: unsafe extern "C" fn(*mut c_void) -> u32,
    pub(crate) time: unsafe extern "C" fn(*mut c_void) -> i64,
    pub(crate) bytes: unsafe extern "C" fn(*mut c_void, Span) -> bool,
    pub(crate) append: unsafe extern "C" fn(*mut c_void, *const Subscriber, usize),
    pub(crate) oversize: unsafe extern "C" fn(*mut c_void, usize),
}
/// # Safety
/// Table has eight entries, sequence is null or exclusively writable, vars has count entries.
/// Text callbacks copy values; the boolean marks static envelope keys.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_emit(
    table: *const [Subscriber; MAX_EVENT_PLUGINS],
    sequence: *mut Sequence,
    event: u32,
    vars: *const Var,
    count: usize,
    ops: *const Emit,
) {
    if event as usize >= EVENT_COUNT || !xp_plugin_any(table, event) {
        return;
    }
    let vars = if count == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(vars, count)
    };
    emit(&*table, sequence.as_ref(), event, vars, &*ops);
}
impl Emit {
    pub(super) fn nonce(&self) -> u32 {
        // SAFETY: the fixture keeps its operations and context live for this call.
        unsafe { (self.random)(self.ctx) }
    }
    pub(super) fn clock(&self) -> i64 {
        // SAFETY: time uses the same borrowed context.
        unsafe { (self.time)(self.ctx) }
    }
    pub(super) fn concat(&self, b: &[u8]) -> bool {
        // SAFETY: the legacy sink copies the span synchronously.
        unsafe { (self.bytes)(self.ctx, Span::new(b)) }
    }
    pub(super) fn append(&self, sub: &Subscriber, size: usize) {
        // SAFETY: the host writer cannot retain the subscriber or context.
        unsafe { (self.append)(self.ctx, sub, size) }
    }
    pub(super) fn oversize(&self, n: usize) {
        // SAFETY: the diagnostic callback receives only a count and live context.
        unsafe { (self.oversize)(self.ctx, n) }
    }
}
