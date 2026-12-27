// SAFETY(unsafe_code): Rust borrows the native Arduino String and HalFile in nonmoving, scoped slots.
use super::{Span, Subscriber, MAX_OUTBOX_BYTES};
use core::mem::MaybeUninit;

// Private storage. A slot is initialized exactly once at its final address.
// The paired native destructor runs before the storage goes out of scope.
#[repr(C, align(8))]
pub(crate) struct Line([MaybeUninit<usize>; 24]);
#[repr(C, align(8))]
struct Outbox([MaybeUninit<usize>; 12]);

unsafe extern "C" {
    safe fn xp_event_nonce() -> u32;
    safe fn xp_event_clock() -> i64;
    fn xp_event_line_init(slot: &mut Line);
    fn xp_event_line_drop(slot: &mut Line);
    fn xp_event_concat(slot: &mut Line, part: Span) -> bool;
    fn xp_outbox_init(slot: &mut MaybeUninit<Outbox>, sub: &Subscriber);
    fn xp_outbox_drop(slot: &mut Outbox);
    // SAFETY: only an initialized, exclusively borrowed Outbox can reach these
    // operations. The HAL handles closed files and copies the line synchronously.
    safe fn xp_outbox_open(slot: &mut Outbox) -> bool;
    safe fn xp_outbox_close(slot: &mut Outbox);
    safe fn xp_outbox_remove(slot: &mut Outbox);
    safe fn xp_outbox_size(slot: &mut Outbox) -> u64;
    safe fn xp_outbox_write(slot: &mut Outbox, line: &Line) -> usize;
    safe fn xp_outbox_rollback(slot: &mut Outbox, before: u64);
    safe fn xp_outbox_flush(slot: &mut Outbox);
}
impl Drop for Line {
    fn drop(&mut self) {
        // SAFETY: with_line initialized this String and all appends have ended.
        unsafe { xp_event_line_drop(self) }
    }
}
struct File<'a>(&'a mut Outbox);
impl Drop for File<'_> {
    fn drop(&mut self) {
        // SAFETY: append initialized the path and file. Destruction closes the remaining file.
        unsafe { xp_outbox_drop(self.0) }
    }
}
#[inline]
pub(crate) fn with_line(write: impl FnOnce(&mut Line)) {
    let mut line = Line([MaybeUninit::uninit(); 24]);
    // SAFETY: unique, aligned storage, never moved after construction.
    unsafe { xp_event_line_init(&mut line) };
    write(&mut line)
}
impl Line {
    pub(super) fn nonce(&self) -> u32 {
        xp_event_nonce()
    }

    pub(super) fn concat(&mut self, part: &[u8]) -> bool {
        // SAFETY: concat copies this live slice into the initialized String.
        unsafe { xp_event_concat(self, Span::new(part)) }
    }
    pub(super) fn oversize(&self, n: usize) {
        crate::net_log::oversize(n)
    }
    #[inline(never)]
    pub(super) fn append(&self, sub: &Subscriber, len: usize) {
        let mut slot = MaybeUninit::<Outbox>::uninit();
        // SAFETY: the directory is terminated by subscription decoding. The storage stays here.
        let mut file = unsafe {
            xp_outbox_init(&mut slot, sub);
            File(slot.assume_init_mut())
        };
        if !file.open() {
            crate::net_log::open_error(sub.name());
            return;
        }
        // The inherited threshold uses the low word. Rollback needs the full offset.
        if file.size() as u32 > MAX_OUTBOX_BYTES as u32 {
            xp_outbox_close(file.0);
            xp_outbox_remove(file.0);
            if !file.open() {
                return;
            }
            crate::net_log::over_cap(sub.name());
        }
        let before = file.size();
        if xp_outbox_write(file.0, self) != len {
            crate::net_log::short_write(sub.name());
            xp_outbox_rollback(file.0, before);
        }
        xp_outbox_flush(file.0);
    }
}
impl File<'_> {
    fn open(&mut self) -> bool {
        xp_outbox_open(self.0)
    }
    fn size(&mut self) -> u64 {
        xp_outbox_size(self.0)
    }
}
pub(super) fn clock() -> i64 {
    xp_event_clock()
}
