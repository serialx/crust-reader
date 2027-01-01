//! Test builds only. All three stacks grow down. Count untouched words,
//! including initial thread frames as used. This is a C3 (single core)
//! measurement, not an overflow guard. The esp-hal guard remains active.
use core::{
    arch::asm,
    sync::atomic::{AtomicUsize, Ordering},
};

const PATTERN: u32 = 0xa55a_1ee1;
pub static IO: Mark = Mark::new();
pub static APP: Mark = Mark::new();
pub static RENDER: Mark = Mark::new();

pub struct Mark {
    low: AtomicUsize,
    top: AtomicUsize,
}
impl Mark {
    const fn new() -> Self {
        Self {
            low: AtomicUsize::new(0),
            top: AtomicUsize::new(0),
        }
    }

    /// Call from this stack on entry. Leave the guard at byte 60 alone.
    /// Stack<N> has a 16-byte aligned guard prefix (zero or 64 bytes on
    /// this target). Starting at +64 gives a conservative bound in both.
    pub(super) unsafe fn start(&self, bottom: usize) {
        let low = bottom + 64;
        critical_section::with(|_| {
            let limit: usize;
            // SAFETY: the supplied range is below this stack's live frames,
            // above its guard, and has no red zone on RV32. Interrupts are
            // masked. There are no references into this unused range.
            unsafe {
                asm!(
                    "mv {limit}, sp",
                    "2: bgeu {p}, {limit}, 3f",
                    "sw {pattern}, 0({p})",
                    "addi {p}, {p}, 4",
                    "j 2b",
                    "3:",
                    p = inout(reg) low => _,
                    limit = out(reg) limit,
                    pattern = in(reg) PATTERN,
                    options(nostack),
                );
            }
            self.top.store(limit, Ordering::Relaxed);
            self.low.store(low, Ordering::Release);
        });
    }

    fn unused(&self) -> usize {
        let low = self.low.load(Ordering::Acquire);
        if low == 0 {
            return 0;
        }
        let limit = self.top.load(Ordering::Relaxed);
        let mut cursor = low;
        // SAFETY: only invoked with all other threads suspended on this
        // single core. Bound every load by the initialized span. The raw
        // stack words never cross into Rust as values, only the count does.
        unsafe {
            asm!(
                "2: bgeu {p}, {limit}, 3f",
                "lw {v}, 0({p})",
                "bne {v}, {pattern}, 3f",
                "addi {p}, {p}, 4",
                "j 2b",
                "3:",
                p = inout(reg) cursor,
                limit = in(reg) limit,
                pattern = in(reg) PATTERN,
                v = out(reg) _,
                options(readonly, nostack),
            );
        }
        cursor - low
    }
}

pub fn log() {
    let [io, application, render] =
        critical_section::with(|_| [IO.unused(), APP.unused(), RENDER.unused()]);
    esp_println::println!("stack unused io={io} application={application} render={render}");
}
