// SAFETY(unsafe_code): Standalone host runner. The canvas, stream and command
// loans end synchronously. No Rust view is kept over native growth or release.
#![feature(allocator_api, alloc_error_hook)]
#![allow(dead_code, unused_imports, unused_unsafe, private_interfaces)]
use std::{
    alloc::{GlobalAlloc, Layout as Allocation},
    cell::{Cell, UnsafeCell},
    collections::TryReserveError,
    ffi::{c_char, c_void, CStr},
    mem::{self, MaybeUninit},
    ptr,
};
use xp_core::i18n::ids::*;
use xp_ui::{
    ffi::{Buffer, SceneView},
    model::{Input, BACK, TOUCH_RELEASED},
    runtime::SceneGate,
    scene::Error,
    updates::{state::*, view, Feedback, Layout},
};
type Raw = *mut c_void;
extern "C" {
    fn exhausted() -> !;
    fn acquire(n: usize, name: *const c_char, checked: bool) -> Raw;
    fn relinquish(p: Raw);
    fn mark(kind: *const c_char, a: i32, b: i32, c: i32);
    fn borrowed(kind: *const c_char, i: u32, text: *const c_char);
    fn replace_source();
    fn translation(i: usize) -> *const c_char;
    fn mode(recorded: bool, buffered_ok: bool);

    fn edge(canvas: Raw);
    fn cache_result(canvas: Raw, ok: u32, failed: u32);
}
struct Observed;
#[global_allocator]
static HEAP: Observed = Observed;
// SAFETY: The C allocator is malloc/free, including for untracked setup work.
// The owner, JSON window and text buffers need at most pointer alignment.
unsafe impl GlobalAlloc for Observed {
    unsafe fn alloc(&self, l: Allocation) -> *mut u8 {
        if l.align() > 16 {
            return ptr::null_mut();
        }
        acquire(l.size(), c"rust".as_ptr(), true).cast()
    }
    unsafe fn dealloc(&self, p: *mut u8, _: Allocation) {
        relinquish(p.cast());
    }
}
macro_rules! mark {
    ($name:expr,$a:expr,$b:expr,$c:expr) => {
        unsafe { crate::mark($name.as_ptr(), $a as i32, $b as i32, $c as i32) }
    };
}
macro_rules! println {($($v:tt)*)=>{{use std::io::Write;let mut bytes=[0u8;192];write!(&mut bytes[..],$($v)*).unwrap();unsafe{crate::puts(bytes.as_ptr().cast());}}}}
mod app {
    use crate::{settings, App};
    pub(crate) mod scene {
        pub(crate) mod list_host;
    }
}
mod paint;
mod panel;
mod services;
use model::Model;
use services::*;
include!("text.rs");
include!("owner.rs");

use sync::ModelCell;
type Owner = stable_owner::StableOwner<Screen>;
impl Owner {
    unsafe fn session(init: impl FnOnce(*mut Screen)) -> Option<Self> {
        stable_owner::allocate(init).map(Self::from)
    }
}
mod abi {
    use super::*;
    pub struct Runtime {
        pub render_lock: unsafe fn() -> Raw,
        pub render_unlock: unsafe fn(Raw),
        pub model_lock: unsafe fn(),
        pub model_unlock: unsafe fn(),
    }
}
static RUNTIME: abi::Runtime = abi::Runtime {
    render_lock: || {
        mark!(c"render", 1, 0, 0);
        ptr::null_mut()
    },
    render_unlock: |_| {
        mark!(c"render", 0, 0, 0);
    },
    model_lock: || {
        mark!(c"model", 1, 0, 0);
    },
    model_unlock: || {
        mark!(c"model", 0, 0, 0);
    },
};
include!("locks.rs");
struct Screen {
    catalog: UnsafeCell<Catalog>,
    cancel: Cell<bool>,
    kind: Kind,
    canvas: Raw,
    app: &'static App,
    model: ModelCell<Model>,
    suspended: Cell<bool>,
    path: Cell<Option<Text>>,
    size: Cell<u32>,
}
thread_local! {
    static SECOND:Cell<&'static[u8]>=const{Cell::new(b"")};
    static RETRIES:Cell<u8>=const{Cell::new(0)};
}
fn sample(s: &State) {
    mark!(c"sample", s.kind, s.phase, s.popup_active);
    mark!(
        c"selection",
        s.nav().navigation_revision,
        s.nav().selected,
        s.last_percent
    );
}
fn observed_build(
    s: &State,
    layout: &Layout,
    sources: view::Sources<'_>,
    commands: &mut [xp_ui::scene::Command],
    feedback: &mut Feedback,
) -> Result<xp_ui::settings::view::Prepared, Error> {
    let result = if RETRIES.get() > 0 {
        RETRIES.set(RETRIES.get() - 1);
        Err(Error::Capacity)
    } else if scenario(b"bad-build") {
        Err(Error::Invalid)
    } else {
        view::prepare(s, layout, sources, commands, feedback)
    };
    let (status, count) = match &result {
        Ok(ready) => (1, ready.command_count),
        Err(Error::Capacity) => (2, 0),
        Err(_) => (0, 0),
    };
    mark!(c"build", status, commands.len(), count);
    if status == 1 {
        mark!(
            c"feedback",
            feedback.list.selected,
            feedback.last_percent,
            feedback.rendered
        );
        for cmd in &commands[..usize::from(count)] {
            if cmd.resource == 0x8000_0003 {
                mark!(c"first-bar", cmd.rect.y, cmd.rect.h, cmd.font);
                break;
            }
        }
    }
    result
}
fn observed_publish(m: &mut Model, old: &State, f: &Feedback) -> bool {
    mark!(c"live", m.state.kind, m.state.phase, m.state.popup_active);
    let ok = m.publish(old, f);
    mark!(c"publish", ok, m.ready, m.state.nav().selected);
    ok
}
unsafe extern "C" fn visit() {}
impl Screen {
    fn interleave(&self) {
        match CASE.get() {
            b"stale" if self.model.with(|m| m.state.phase == font::FAMILIES) => {
                self.model.with(|m| m.state.phase = font::FAILED)
            }
            b"popup" => self.model.with(|m| m.state.popup_active ^= 1),
            b"cursor" if self.model.with(|m| m.state.phase == font::FAMILIES) => {
                self.model.with(|m| {
                    let nav = m.state.nav_mut();
                    nav.navigation_revision += 1;
                    nav.selected = 2;
                })
            }
            _ => {}
        }
    }
    fn replay(&self) {
        let _render = self.app.render_lock();
        unsafe {
            for repeat in [false, true] {
                let out = if repeat { self.canvas } else { ptr::null_mut() };
                let visitor: panel::Use = if repeat { None } else { Some(visit) };
                let ok = paint::replay::xp_update_replay(
                    self.canvas,
                    visitor,
                    ptr::null_mut(),
                    out,
                    repeat,
                );
                mark!(c"replay", repeat, ok, 0);
            }
        }
    }
    fn frame(&self) {
        let _render = self.app.render_lock();
        unsafe { self.draw() };
        self.model
            .with(|m| mark!(c"ready", m.ready, m.state.phase, m.state.last_percent));
    }
    fn fonts(&self) {
        self.load_fonts();
        self.frame();
        if self.model.with(|m| m.state.phase == font::GROUPS) {
            let group = match CASE.get() {
                b"group32" => 32,
                b"duplicate" => 2,
                _ => 1,
            };
            self.model.with(|m| m.state.groups.selected = group);
            self.activate(group);
            self.frame();
        }
        if !self
            .model
            .with(|m| m.state.phase == font::FAMILIES && m.ready)
        {
            return;
        }
        self.model.with(|m| m.state.list.selected = 2);
        self.frame();
        self.replay();
        match CASE.get() {
            b"bank-edge" => {
                {
                    let _render = self.app.render_lock();
                    let _lock = self.lock();
                    unsafe {
                        edge(self.canvas);
                    }
                }
                self.replay();
                self.frame();
            }
            b"resize" | b"limit" => {
                RETRIES.set(if scenario(b"limit") { 5 } else { 1 });
                self.frame();
                self.replay();
                self.frame();
            }
            b"ttf-folder" | b"ttf-loose" => {
                // Select the family even when Update all precedes it.
                self.activate(self.catalogue().rows(font::FAMILIES) - 1);
            }
            b"ttf-update-all" => self.activate(0),
            b"delete" | b"delete-error" | b"delete-loose" | b"delete-retry" => {
                self.activate(2);
                self.delete(false);
                self.frame();
                if scenario(b"delete-loose") {
                    self.activate(2);
                } else if scenario(b"delete-retry") {
                    let input = Input {
                        released: xp_ui::model::CONFIRM,
                        ..Input::default()
                    };
                    let count = self.catalogue().families.len() as i32;
                    let effect = self.model.with(|m| {
                        assert!(m.update(input, 0, count, false));
                        mem::take(&mut m.pending).0
                    });
                    self.action(effect.action, effect.value);
                }
            }
            b"paced" | b"wrapped" | b"back" | b"home" | b"failed" => self.activate(0),
            b"progress-replay" | b"download" | b"update" | b"get-error" | b"dir-error"
            | b"crc-error" | b"magic-error" | b"read-error" => {
                self.activate(i32::from(scenario(b"update")));
                self.frame();
            }
            b"nested" => {
                {
                    let _lock = self.lock();
                    unsafe {
                        self.status(0, false);
                    }
                }
                self.frame();
                let _render = self.app.render_lock();
                unsafe {
                    replace_source();
                }
                let _lock = self.lock();
                unsafe {
                    self.clear_rows();
                }
            }
            b"reload" => {
                INPUT.set(SECOND.get());
                self.load_fonts();
                self.replay();
                self.frame();
            }
            _ => {}
        }
    }
}
#[no_mangle]
unsafe extern "C" fn drive(name_arg: *const c_char, bytes: *const u8, n: usize) {
    // SAFETY: All three C arguments refer to this process's fixture, argv
    // and static input. There is exactly one drive per process.
    std::alloc::set_alloc_error_hook(|_| unsafe { exhausted() });
    CASE.set(CStr::from_ptr(name_arg).to_bytes());
    let mut data = core::slice::from_raw_parts(bytes, n).split(|b| *b == 0);
    INPUT.set(data.next().unwrap());
    SECOND.set(data.next().unwrap_or_default());

    let kind = match CASE.get() {
        b"current" | b"check-error" | b"newer" | b"install" | b"wrong-device"
        | b"install-error" | b"popup" | b"buffered" | b"no-list" | b"paint-error"
        | b"bad-build" => Kind::Ota,
        b"sd" | b"invalid" | b"probe-error" | b"too-small" | b"too-large" | b"device-error"
        | b"write-error" | b"wrong-image" => Kind::Sd,
        b"cache" | b"cache-error" => Kind::Cache,
        _ => Kind::Fonts,
    };
    mark!(c"owner-size", mem::size_of::<Screen>(), 0, 0);
    let Some(s) = make(app().unwrap(), kind, false, None) else {
        return;
    };
    CANVAS.set(s.canvas);
    mode(
        !scenario(b"buffered") && !scenario(b"paint-error"),
        !scenario(b"paint-error"),
    );
    match kind {
        Kind::Fonts => s.fonts(),
        Kind::Ota => {
            s.joined(true);
            s.frame();
            if s.model.with(|m| m.state.phase == ota::CONFIRM) && !scenario(b"newer") {
                s.model.with(|m| m.state.popup_active = 0);
                s.install();
                s.frame();
            }
        }
        Kind::Sd => {
            if let Ok(path) = Text::copy(b"/firmware.bin") {
                s.picked(Some(path));
                if s.model.with(|m| m.state.phase == sd::CONFIRM) {
                    s.confirmed(false);
                }
                s.frame();
            }
        }
        Kind::Cache => {
            s.frame();
            s.action(Action::Clear as u8, 0);
            s.frame();
        }
    }
    if !scenario(b"nested") {
        s.replay();
    }
    if !scenario(b"one") {
        replace_source();
        s.replay();
    }
    let _render = s.app.render_lock();
    s.exit();
    s.model.with(|m| mark!(c"exit-ready", m.ready, 0, 0));
    drop(s);
}

include!("observe.rs");
