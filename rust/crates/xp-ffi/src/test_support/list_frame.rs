//! Show a real recorded list, a popup above it and the replay of both. HomeListBands.cpp
//! supplies the native renderer and compares the rows with it.
extern crate alloc;
use super::{
    layers::{self, Entry, Panel, Raw, Receipt, Refusal, Request, Stack, BUDGET},
    record::{self, Below},
};
use crate::{
    page_render::direct::Target,
    ui_plan::{xp_ui_plan_replay, Plan, Recorder},
};
use alloc::boxed::Box;
use core::{ffi::c_void, ptr};
use xp_core::glyph::GlyphTarget;
use xp_ui::ffi::SceneView;

type Draw = unsafe extern "C" fn(*mut c_void, *mut Plan);

#[repr(C)]
pub struct Update {
    page: *const Target,
    scene: *const SceneView,
    recorder: *const Recorder,
    draw: Draw,
    context: *mut c_void,
    font: i32,
    /// Compare pixels, as the X3 with a UC8279d does.
    pixels: bool,
    forward: bool,
    strip: *mut u8,
    /// The rows of the list, of the popup update and of a later replay.
    shown: [*mut u8; 3],
}

/// The recorded list, compared with the native plan.
#[repr(C)]
#[derive(Default)]
pub struct Facts {
    signature: u32,
    generation: u32,
    bytes: usize,
    partial: bool,
}

struct Host<'a> {
    update: &'a Update,
    generation: u32,
    installed: *mut Frame<'a>,
}
type Frame<'a> = layers::Frame<Host<'a>>;

impl layers::Ports for Host<'_> {
    type Plan = Box<Plan>;
    fn panel(&self) -> Panel {
        let t = unsafe { &(*self.update.page).glyphs };
        Panel {
            height: t.height as usize,
            stride: t.stride as usize,
            forward: self.update.forward,
        }
    }
    fn pixels(&self) -> bool {
        self.update.pixels
    }
    fn windowed(&self) -> bool {
        false
    }
    fn strip(&self) -> *mut u8 {
        self.update.strip
    }
    unsafe fn replay(&self, plan: &Box<Plan>, out: *mut u8, first: usize, rows: usize) -> bool {
        let target = &(*self.update.page).glyphs;
        let band = GlyphTarget {
            buffer: out,
            buffer_len: rows as u32 * target.stride as u32,
            origin_y: first as i32,
            rows: rows as i32,
            strip: 1,
            ..ptr::read(target)
        };
        xp_ui_plan_replay(&**plan, &band)
    }
    unsafe fn record(
        &mut self,
        _: &Entry,
        budget: usize,
        partial: &mut bool,
    ) -> Result<Box<Plan>, Refusal> {
        let below = Below {
            font: self.update.font,
            keep_list: false,
            header: Some(c"0"),
        };
        let update = self.update;
        record::popup(
            &*update.page,
            budget,
            &below,
            &mut self.generation,
            partial,
            |_| {},
            &mut |plan| (update.draw)(update.context, plan),
        )
    }
    unsafe fn bounds(&mut self, _: *const u8) -> [i32; 4] {
        [0; 4]
    }
    unsafe fn install(&mut self, source: *mut layers::Frame<Self>) -> Result<(), Refusal> {
        if record::generation((*self.update.page).fonts) != self.generation {
            return Err(Refusal::Stale);
        }
        self.installed = source;
        Ok(())
    }
    unsafe fn detach(&mut self) {
        self.installed = ptr::null_mut();
    }
    unsafe fn window(&mut self, _: u8, _: &Box<Plan>, _: u32) {}
    fn forget_window(&mut self) {}
    unsafe fn geometry(&mut self, _: Raw) {}
    unsafe fn flash(&self, _: *const u8) -> bool {
        true
    }
}

/// Record the list as the device frame does. The plan facts go back to the fixture.
unsafe fn frame<'a>(update: &'a Update, facts: &mut Facts) -> Result<Frame<'a>, Refusal> {
    let page = &*update.page;
    let list = record::list(page, &*update.scene, &*update.recorder, BUDGET, |_| {})?;
    *facts = Facts {
        signature: layers::Plan::signature(&list.plan, layers::SEED),
        generation: list.generation,
        bytes: layers::Plan::bytes(&list.plan),
        partial: list.partial,
    };
    let host = Host {
        update,
        generation: list.generation,
        installed: ptr::null_mut(),
    };
    let stack = Stack::new(list.plan, false, 0);
    Ok(layers::Frame::new(host, stack, false, list.partial))
}

/// The panel asks for its bands. The fixture keeps them as one picture.
unsafe fn refresh(frame: *mut Frame<'_>, out: *mut u8) {
    let host = &(*frame).ports;
    assert!(ptr::eq(host.installed, frame));
    let (panel, strip) = (layers::Ports::panel(host), host.update.strip);
    for (y, n) in panel.bands() {
        assert!((*frame).feed(strip, y, n));
        ptr::copy_nonoverlapping(strip, out.add(y * panel.stride), n * panel.stride);
    }
}

unsafe fn run(update: &Update, facts: &mut Facts, step: &mut u8) -> Result<(), Refusal> {
    let mut receipt: Receipt = {
        let mut list = frame(update, facts)?;
        let raw = ptr::from_mut(&mut list);
        let shown = list.show(1, None, || refresh(raw, update.shown[0]));
        list.detach();
        shown?.unwrap()
    };
    *step = 10;
    {
        let mut kept = frame(update, &mut Facts::default())?;
        kept.reproduce(&receipt)?;
        let raw = ptr::from_mut(&mut kept);
        let request = Request::Message(c"popup".as_ptr().cast());
        let shown = kept
            .raise(&receipt, &request, true)
            .and_then(|next| kept.submit(&mut receipt, &next, || refresh(raw, update.shown[1])));
        kept.detach();
        assert!(shown?);
    }
    *step = 20;
    let mut kept = frame(update, &mut Facts::default())?;
    kept.reproduce(&receipt)?;
    let panel = layers::Ports::panel(&kept.ports);
    for (y, n) in panel.bands() {
        let out = update.shown[2].add(y * panel.stride);
        kept.read(&receipt, true, out, y, n)?;
    }
    Ok(())
}

/// 0 is a complete run. The tens name the step and the ones its refusal.
///
/// # Safety
/// `update` points to live objects of the fixture that nobody else changes.
#[no_mangle]
pub unsafe extern "C" fn xp_app_test_list_frame(update: *const Update, facts: *mut Facts) -> u8 {
    let mut step = 0;
    match run(&*update, &mut *facts, &mut step) {
        Ok(()) => 0,
        Err(refusal) => step + 1 + refusal as u8,
    }
}
