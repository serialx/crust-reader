//! Unlinked frame probe. External calls stand in for the activity and clock.
#![no_std]
#![allow(dead_code)]
mod lwip;
#[path = "../../rust/crates/xp-core/tests/web_wire/mod.rs"]
mod wire;
use core::hint::black_box;
use wire::{session::*, websocket::*, *};

pub struct Activity;
pub struct Timer;
type Net = lwip::Network<Timer>;
extern "Rust" {
    fn tick() -> u32;
    fn pause(n: u32);
    fn observe(data: &[u8]) -> bool;
}
// SAFETY: probe-only external operations consume their arguments synchronously.
impl Clock for Timer {
    fn now(&self) -> u32 {
        unsafe { tick() }
    }
    fn delay(&self, n: u32) {
        unsafe { pause(n) }
    }
    fn yield_task(&self) {
        self.delay(0)
    }
}
impl Handler for Activity {
    fn data(&mut self, r: &Request, p: Option<&Part<'_>>, s: Stage, n: usize, b: &[u8]) {
        black_box((r, p, s, n));
        unsafe {
            observe(b);
        }
    }
    fn handle(&mut self, r: &Request) {
        black_box(r);
    }
}
impl Events for Activity {
    fn digest(&self, k: &[u8], g: &[u8]) -> [u8; 20] {
        black_box((k, g));
        black_box([0; 20])
    }
    fn event(&mut self, e: Event, b: &[u8], out: &mut impl Output) -> Result<()> {
        black_box(e);
        if unsafe { observe(b) } {
            text(out, b)?
        }
        Ok(())
    }
}
impl Service for Activity {
    #[inline(never)]
    fn dispatch(&mut self, r: Request, ap: bool, out: &mut impl Output) -> Result<()> {
        black_box((&r, r.redirect(ap)));
        let mut w = response::Writer::start(
            out,
            r.minor,
            black_box(200),
            b"text/plain",
            &[],
            black_box(None),
        )?;
        w.content(black_box(&r.path))?;
        w.finish()
    }
    fn select_client(&mut self, id: usize) {
        black_box(id);
    }
    fn active(&self) -> bool {
        black_box(false)
    }
    fn file_open(&self) -> bool {
        black_box(false)
    }
    fn abort(&mut self) {
        black_box(self);
    }
    fn hostname(&self) -> &[u8] {
        black_box(b"")
    }
    fn failure(&mut self, e: Error) {
        black_box(e);
    }
}
#[no_mangle]
pub fn probe(session: &mut Session<Net>, n: &Net, app: &mut Activity, action: u8) {
    match action {
        0 => {
            let _ = session.start(n, true);
        }
        1 => session.pump(n, app),
        2 => session.suspend(n, app),
        3 => {
            let _ = session.resume(n);
        }
        _ => session.stop(n, app),
    }
}
#[no_mangle]
pub static LAYOUT: [usize; 3] = [
    core::mem::size_of::<Session<Net>>(),
    core::mem::size_of::<Client>(),
    core::mem::size_of::<Request>(),
];
