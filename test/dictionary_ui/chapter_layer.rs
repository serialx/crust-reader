// SAFETY(unsafe_code): The host replay owns each raw plan and lends live layer and strip storage to send.
// Physical boundary for the replayable label. Run send with a real, live
// DisplaySource. Detaching the transfer must leave the layer available.
use crate::{app::App, *};
use std::mem;
const ROWS: usize = 80;
struct Request {
    message: *const u8,
    bounds: *const [i32; 4],
    progress: i32,
    refresh: fn(()),
    options: *const (),
}
fn bounds(_: &App, _: *const u8) -> [i32; 4] {
    [0; 4]
}
fn renderer() {}
fn fonts() {}
mod record {
    pub fn generation(_: ()) -> u32 {
        1
    }
}
mod popup {
    use super::*;
    pub(super) use crate::Facts;
    pub fn fast(_: ()) {
        event('F');
    }
    pub fn record_bar(_: &App, _: [i32; 4], _: i16, _: &mut Plan) {
        unreachable!()
    }
    pub fn label(app: &App, data: *const u8, _: i16, _: &mut Plan) {
        let label = [2, 3]
            .map(|id| app.resources.translate(id))
            .into_iter()
            .find(|t| t.0.as_ptr() == data)
            .unwrap();
        state(|s| s.chapter.push(std::str::from_utf8(label.0).unwrap()));
    }
}
unsafe extern "C" fn xp_popup_layer_feed(_: Raw, _: *mut u8, _: u16, _: u16) -> u32 {
    0
}
fn xp_native_screen_replace_pending(source: &mut DisplaySource) -> bool {
    app::app().unwrap().epub.source(source)
}
struct Layer(Item);
impl Layer {
    fn source(&self) -> &Self {
        self
    }
}
fn xp_native_source_publish(layer: &Layer) {
    state(|s| {
        assert!(!s.active.is_null());
        s.chapter.push("publish");
        s.shown = Some(layer as *const Layer as usize);
    });
}
struct Snapshot {
    layer: Layer,
    first: bool,
    inverted: bool,
    generation: u32,
    strip: *mut u8,
}
impl Snapshot {
    fn paint(&self, _: *mut u8, _: usize, _: usize) -> bool {
        true
    }
}
unsafe fn show(app: &App, request: &Request, chapter: bool) -> Result<(), ()> {
    if fault() == DenyPlan {
        return Err(());
    }
    let mut strip = [0; 7920];
    let mut snap = Snapshot {
        layer: Layer(Item {
            data: request.message,
            value: -1,
            bar: false,
            chapter,
        }),
        generation: 1,
        inverted: false,
        first: false,
        strip: strip.as_mut_ptr(),
    };
    let paint = |layer: &Layer| {
        let mut plan = Box::from_raw(xp_ui_plan_create(792, 528, 24560));
        draw(app, std::slice::from_ref(&layer.0), &mut plan);
    };
    paint(&snap.layer);
    assert!(snap.send(request));
    assert_eq!(
        state(|s| s.shown.take()),
        Some(ptr::from_ref(&snap.layer) as usize)
    );
    paint(&snap.layer);
    Ok(())
}
