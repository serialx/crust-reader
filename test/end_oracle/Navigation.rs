// SAFETY(unsafe_code): The frozen and live navigation fixtures call the host driver synchronously with live C strings and return lock tokens to the same driver.
// Test services use the seven callbacks installed by ActivityManager::begin.
use app::{Activity, Application, Services, Transition, TransitionKind};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::{c_char, c_void};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};

unsafe extern "C" {
    fn trace(name: *const c_char, a: i64, b: i64, c: i64);
    safe fn fault_is(n: i32) -> bool;
    fn lock_render() -> *mut c_void;
    fn try_render() -> *mut c_void;
    fn unlock_render(token: *mut c_void);
    fn remote(button: u8) -> u8;
    fn delay_ms(ms: u32);
    fn yield_task();
}

macro_rules! event {
    ($name:literal, $a:expr, $b:expr, $c:expr) => {
        // SAFETY: static terminated name, scalar arguments, synchronous sink.
        unsafe {
            trace(
                concat!($name, "\0").as_ptr().cast(),
                $a as i64,
                $b as i64,
                $c as i64,
            )
        }
    };
}

include!("load.rs");
include!("idle.rs");
include!("remote.rs");

struct Allocator;
static DENY: AtomicBool = AtomicBool::new(false);

// SAFETY: all successful allocations delegate to System with the original layout.
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if DENY.swap(false, Ordering::SeqCst) {
            event!("reserve.denied", layout.size(), layout.align(), 0);
            return std::ptr::null_mut();
        }
        // SAFETY: this is the allocator's unchanged layout.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: System returned this address for this layout.
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOC: Allocator = Allocator;

struct Owner(Weak<App>, u8);
impl Activity for Owner {
    type Target = u8;
    fn target(&self) -> u8 {
        self.1
    }
    fn is_reader(&self) -> bool {
        self.1 == 1
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        if let Some(app) = self.0.upgrade() {
            app.observe(c"drop", self.1);
            if self.1 == 8 {
                app.navigation.queue(Transition::Replace(app.owner(10)));
            }
        }
    }
}

struct Runtime {
    render_unlock: unsafe extern "C" fn(*mut c_void),
    render_try_lock: unsafe extern "C" fn() -> *mut c_void,
    input_remote_click: unsafe extern "C" fn(u8) -> u8,
    delay_ms: unsafe extern "C" fn(u32),
    yield_task: unsafe extern "C" fn(),
}
impl Runtime {
    fn power_saving(&self, on: u8) {
        event!("power.saving", on, 0, 0);
    }
    fn wait_ms(&self, ms: u32) {
        unsafe { (self.delay_ms)(ms) }
    }
    unsafe fn idle_wait(&self, a: u32, b: u32) {
        event!("idle.wait", a, b, 0);
    }
}

static RUNTIME: Runtime = Runtime {
    render_unlock: unlock_render,
    render_try_lock: try_render,
    input_remote_click: remote,
    delay_ms,
    yield_task,
};

struct RenderGuard {
    token: *mut c_void,
    runtime: &'static Runtime,
}
include!("guard.rs");

struct Facts {
    remote_input: u8,
    cpu_hold: u8,
}
fn elapsed(_: &App, time: u32) -> u32 {
    100 - time
}

struct App {
    source: Weak<App>,
    navigation: Application<Owner>,
    runtime: &'static Runtime,
    defer: Cell<bool>,
    cancel: Cell<bool>,
}
impl App {
    fn new() -> Rc<Self> {
        Rc::new_cyclic(|weak| Self {
            source: weak.clone(),
            navigation: Application::new(),
            runtime: &RUNTIME,
            defer: Cell::new(false),
            cancel: Cell::new(false),
        })
    }
    fn owner(&self, id: u8) -> Owner {
        Owner(self.source.clone(), id)
    }
    fn target_facts(&self) -> Option<Facts> {
        Some(self.snapshot(false, false, false))
    }
    fn snapshot(&self, _: bool, _: bool, _: bool) -> Facts {
        Facts {
            remote_input: 1,
            cpu_hold: 0,
        }
    }
    fn requested(&self) -> bool {
        false
    }
    fn skip_delay(&self) -> bool {
        event!("idle.sample", 0, 0, 0);
        false
    }

    // Even a destructor can synchronously query BOTH navigation cells.
    fn observe(&self, name: &std::ffi::CStr, id: u8) {
        let n = &self.navigation;
        let state = i64::from(n.current().unwrap_or(0)) + 256 * n.parent_count() as i64;
        // SAFETY: the name is borrowed only for this call.
        unsafe { trace(name.as_ptr(), id.into(), state, n.pending_kind() as i64) };
    }
    fn drain(&self) {
        let ok = self.navigation.drain(self);
        event!(
            "drained",
            ok,
            self.navigation.visit(),
            self.navigation.has_reader()
        );
        self.observe(c"state", 0);
    }
}
impl Services<Owner> for App {
    type RenderGuard = RenderGuard;
    type Result = bool;
    fn render_lock(&self) -> RenderGuard {
        // SAFETY: begin installed the manager runtime before these calls.
        RenderGuard {
            token: unsafe { lock_render() },
            runtime: self.runtime,
        }
    }
    fn before_screen_change(&self, reader: bool) -> bool {
        let ok = !self.defer.replace(false);
        event!("before", reader, ok, 0);
        ok
    }
    fn publish(&self, id: Option<u8>, visit: u32) {
        event!(
            "publish",
            id.unwrap_or(0),
            visit,
            self.navigation.parent_count()
        );
    }
    fn clear_header(&self) {
        event!("clear", 0, 0, 0);
    }
    fn enter(&self, id: u8) {
        self.observe(c"enter", id);
        if id == 4 {
            self.navigation.queue(Transition::Push(self.owner(5)));
        }
    }
    fn exit(&self, id: u8) {
        self.observe(c"exit", id);
    }
    fn suspend(&self, id: u8) {
        self.observe(c"suspend", id);
    }
    fn with_result(&self, id: u8, consume: impl FnOnce(bool)) {
        self.observe(c"result.begin", id);
        consume(self.cancel.get());
        self.observe(c"result.end", id);
    }
    fn deliver_result(&self, id: u8, cancelled: bool) {
        self.observe(if cancelled { c"cancel" } else { c"deliver" }, id);
        if !cancelled {
            self.navigation.replace(self.owner(4), self);
        }
    }
    fn failed_push_dropped(&self) {
        self.observe(c"rollback", 0);
    }
    fn home(&self, reader: bool) -> Option<Owner> {
        event!("fallback", reader, 0, 0);
        Some(self.owner(6))
    }
    fn request_update(&self) {
        self.observe(c"update", 0);
    }
    fn missing_pop(&self) {
        self.observe(c"missing", 0);
    }
    fn stack_allocation_failed(&self) {
        self.observe(c"reserve.failed", 0);
    }
    fn prepare_sleep(&self, id: u8) {
        self.observe(c"prepare", id);
    }
    fn freeze_sleep_background(&self, id: u8) {
        self.observe(c"freeze", id);
    }
}

// The fixture passes the complete "in", "out" and "tmp" arrays including NUL.
#[cfg(live_cover)]
#[no_mangle]
extern "C" fn copyCover(
    source: &[u8; 3],
    dest: &[u8; 4],
    temp: &[u8; 4],
    shortage: &mut bool,
) -> bool {
    let result = publication::copy(
        CStr::from_bytes_with_nul(source).unwrap(),
        CStr::from_bytes_with_nul(dest).unwrap(),
        CStr::from_bytes_with_nul(temp).unwrap(),
    );
    *shortage = matches!(result, Err(Error::Shortage));
    result.is_ok()
}

#[no_mangle]
pub extern "C" fn navigation(scenario: u8) {
    let app = App::new();
    // The ownership cases test input while another task holds the render lock.
    // They start with an empty navigation stack.
    const REMOTE_IDLE: u8 = 6;
    if scenario == REMOTE_IDLE {
        let accepted = app.remote_click(3);
        event!("remote.result", accepted, 0, 0);
        idle(&app, 0, 50);
        return;
    }
    let n = &app.navigation;
    n.replace(app.owner(1), &*app);
    match scenario {
        0 | 1 => {
            app.cancel.set(scenario == 1);
            n.queue(Transition::Push(app.owner(2)));
            app.drain();
            n.queue(Transition::Pop);
            app.drain();
        }
        2 => {
            n.replace(app.owner(8), &*app);
            app.defer.set(true);
            app.drain();
            n.replace(app.owner(9), &*app);
            app.drain();
        }
        3 => {
            n.queue(Transition::Push(app.owner(3)));
            DENY.store(true, Ordering::SeqCst);
            app.drain();
            assert!(!DENY.swap(false, Ordering::SeqCst));
            n.queue(Transition::Push(app.owner(3)));
            app.drain();
        }
        4 => {
            for id in 2..4 {
                n.queue(Transition::Push(app.owner(id)));
                app.drain();
            }
            n.prepare_sleep(&*app);
            n.queue(Transition::Sleep(app.owner(7)));
            app.drain();
        }
        _ => {
            n.queue(Transition::Pop);
            app.drain();
        }
    }
}
