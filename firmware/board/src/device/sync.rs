//! Synchronous ownership for the two guest stacks. Never held across an
//! interrupt handler. Only the short model update masks interrupts.
use core::{cell::Cell, ffi::c_void, ptr::NonNull};
use critical_section::{Mutex, RestoreState};
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex, once_lock::OnceLock, signal::Signal,
};
use esp_radio_rtos_driver::semaphore::{SemaphoreHandle as Sem, SemaphoreKind};

pub fn binary() -> Sem {
    Sem::new(SemaphoreKind::Counting { max: 1, initial: 0 })
}
struct Locks {
    paint: Sem,
    done: Sem,
}
pub(super) static SCENE_RELEASED: Signal<CriticalSectionRawMutex, ()> = Signal::new();
static LOCKS: OnceLock<Locks> = OnceLock::new();
#[derive(Default, Clone, Copy)]
struct State {
    owner: Option<bool>,
    requested: u32,
    completed: u32,
    waiting: Option<u32>,
    model: Option<RestoreState>,
}
static STATE: Mutex<Cell<State>> = Mutex::new(Cell::new(State {
    owner: None,
    requested: 0,
    completed: 0,
    waiting: None,
    model: None,
}));
fn edit<T>(f: impl FnOnce(&mut State) -> T) -> T {
    critical_section::with(|cs| {
        let state = STATE.borrow(cs);
        let mut s = state.get();
        let result = f(&mut s);
        state.set(s);
        result
    })
}
pub fn init() {
    LOCKS.get_or_init(|| Locks {
        paint: Sem::new(SemaphoreKind::Mutex),
        done: binary(),
    });
}
fn locks() -> &'static Locks {
    LOCKS.try_get().unwrap()
}
pub fn pending() -> u32 {
    edit(|s| s.requested)
}
pub fn complete(ticket: u32) {
    let wake = edit(|s| {
        s.completed = ticket;
        if let Some(target) = s.waiting
            && ticket.wrapping_sub(target) < 1 << 31
        {
            s.waiting = None;
            return true;
        }
        false
    });
    if wake {
        locks().done.give();
    }
}

#[unsafe(no_mangle)]
extern "C" fn xp_platform_notify_render() {
    edit(|s| s.requested = s.requested.wrapping_add(1));
    super::PAINT.signal(());
}
#[unsafe(no_mangle)]
extern "C" fn board_wait_paint() {
    assert!(!super::board_is_render() && xp_platform_render_owned() == 0);
    edit(|s| {
        assert!(s.waiting.is_none());
        s.requested = s.requested.wrapping_add(1);
        s.waiting = Some(s.requested);
    });
    super::PAINT.signal(());
    assert!(locks().done.take(None));
}
#[unsafe(no_mangle)]
extern "C" fn xp_platform_render_lock_token() -> *const c_void {
    core::ptr::from_ref(&locks().paint).cast()
}
fn take(block: bool) -> *const c_void {
    let paint = &locks().paint;
    if if block {
        paint.take(None)
    } else {
        paint.try_take()
    } {
        edit(|s| s.owner = Some(super::board_is_render()));
        xp_platform_render_lock_token()
    } else {
        core::ptr::null()
    }
}
#[unsafe(no_mangle)]
extern "C" fn xp_platform_render_lock() -> *const c_void {
    take(true)
}
#[unsafe(no_mangle)]
extern "C" fn xp_platform_render_try_lock() -> *const c_void {
    take(false)
}
#[unsafe(no_mangle)]
extern "C" fn xp_platform_render_owned() -> u8 {
    edit(|s| u8::from(s.owner == Some(super::board_is_render())))
}
#[unsafe(no_mangle)]
extern "C" fn xp_platform_render_unlock(token: *const c_void) {
    assert_eq!(token, xp_platform_render_lock_token());
    edit(|s| s.owner = None);
    locks().paint.give();
    SCENE_RELEASED.signal(());
}
#[unsafe(no_mangle)]
extern "C" fn xp_platform_model_lock() {
    // SAFETY: app model's RAII guard calls unlock on the same stack.
    let saved = unsafe { critical_section::acquire() };
    edit(|s| assert!(s.model.replace(saved).is_none()));
}
#[unsafe(no_mangle)]
extern "C" fn xp_platform_model_unlock() {
    let saved = edit(|s| s.model.take().unwrap());
    // SAFETY: this consumes exactly the matching model acquire token.
    unsafe { critical_section::release(saved) };
}
const _: () = assert!(size_of::<RestoreState>() <= size_of::<usize>());
#[unsafe(no_mangle)]
unsafe extern "C" fn board_enter(out: *mut RestoreState) {
    // SAFETY: paired board_leave on this stack. No suspension between calls.
    let state = unsafe { critical_section::acquire() };
    // SAFETY: caller supplies aligned space for the restore token.
    unsafe { out.write(state) };
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_leave(out: *const RestoreState) {
    // SAFETY: board_enter initialized this live guard.
    let state = unsafe { out.read() };
    // SAFETY: releases the innermost acquire on the same stack.
    unsafe { critical_section::release(state) };
}
type Handle = NonNull<()>;
fn create(slot: &mut Option<Handle>, kind: SemaphoreKind) -> *mut Option<Handle> {
    *slot = Some(Sem::new(kind).leak());
    slot
}
#[unsafe(no_mangle)]
extern "C" fn board_lock_init(slot: &mut Option<Handle>) -> *mut Option<Handle> {
    create(slot, SemaphoreKind::Mutex)
}
#[unsafe(no_mangle)]
extern "C" fn board_recursive(slot: &mut Option<Handle>) -> *mut Option<Handle> {
    create(slot, SemaphoreKind::RecursiveMutex)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_lock_drop(slot: &mut Option<Handle>) {
    if let Some(p) = slot.take() {
        // SAFETY: the guest owner destroys this semaphore once after all uses.
        drop(unsafe { Sem::from_ptr(p) });
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_lock_take(slot: &Handle, timeout: u32) -> bool {
    // SAFETY: Guest.h requires initialization before use and drop after the last release.
    let sem = unsafe { Sem::ref_from_ptr(slot) };
    if timeout == 0 {
        sem.try_take()
    } else {
        sem.take((timeout != u32::MAX).then(|| timeout.saturating_mul(1000)))
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_lock_give(slot: &Handle) {
    // SAFETY: same lifetime as board_lock_take.
    unsafe { Sem::ref_from_ptr(slot) }.give();
}

// GCC emits these libatomic calls for the RV32IMC guest. Disabling
// preemption on this single core orders the access with both guest threads.
macro_rules! atomics {
    ($width:ty, $exchange:ident,$compare_exchange:ident) => {
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $exchange(p: *mut $width, value: $width, _order: i32) -> $width {
            critical_section::with(|_| {
                // SAFETY: guest supplies a live aligned atomic of this width.
                unsafe { p.replace(value) }
            })
        }
        #[unsafe(no_mangle)]
        unsafe extern "C" fn $compare_exchange(
            p: *mut $width,
            expected: &mut $width,
            value: $width,
            _success: i32,
            _failure: i32,
        ) -> bool {
            critical_section::with(|_| {
                // SAFETY: guest supplies a live atomic disjoint from expected.
                let old = unsafe { p.read() };
                if old == *expected {
                    // SAFETY: still exclusive inside this same critical section.
                    unsafe { p.write(value) };
                    true
                } else {
                    *expected = old;
                    false
                }
            })
        }
    };
}
atomics!(u8, __atomic_exchange_1, __atomic_compare_exchange_1);
atomics!(u32, __atomic_exchange_4, __atomic_compare_exchange_4);

#[unsafe(no_mangle)]
unsafe extern "C" fn __atomic_fetch_add_4(p: *mut u32, value: u32, _order: i32) -> u32 {
    critical_section::with(|_| {
        // SAFETY: guest passes an aligned, initialized 32-bit atomic.
        let old = unsafe { p.read() };
        // SAFETY: no other guest operation can intervene before this write.
        unsafe { p.write(old.wrapping_add(value)) };
        old
    })
}
#[unsafe(no_mangle)]
unsafe extern "C" fn __atomic_fetch_sub_4(p: *mut u32, value: u32, order: i32) -> u32 {
    // SAFETY: same contract as fetch_add, with the inverse increment.
    unsafe { __atomic_fetch_add_4(p, value.wrapping_neg(), order) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn xp_display_platform_increment(generation: *mut u32) -> u32 {
    // SAFETY: xp-display provides its live, aligned atomic generation counter.
    unsafe { __atomic_fetch_add_4(generation, 1, 5) }.wrapping_add(1)
}

#[unsafe(no_mangle)]
extern "C" fn board_signal(slot: &mut Option<Handle>) {
    *slot = Some(binary().leak());
}

#[cfg(feature = "device_control")]
#[unsafe(no_mangle)]
extern "C" fn board_requested() -> u32 {
    pending()
}
#[cfg(feature = "device_control")]
#[unsafe(no_mangle)]
extern "C" fn board_completed() -> u32 {
    edit(|s| s.completed)
}
