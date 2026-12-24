//! The records of the crash report and the message, and the binding of the other simple
//! screens. Those lend their rebuilt scene to the native list recorder. Only the list
//! service touches the native receipt prefix.
use super::*;
use scene::list::{Replay, Use};
#[cfg(not(feature = "simple-band-compare"))]
use scene::{
    kept_list::Detached,
    list::{
        layered::Window,
        leaves::{self, Custom, Header, Leaf},
    },
    slot::{self, Publish, Slot},
};
use xp_ui::scene::Scene;
#[cfg(not(feature = "simple-band-compare"))]
use xp_ui::{scene::Kind, utility::FOOTER};

type Raw = *mut c_void;
pub(in crate::app) type Receipt = [MaybeUninit<u32>; 13];

#[cfg(not(feature = "simple-band-compare"))]
#[repr(C)]
struct Crash {
    slot: Slot,
    panic: *const u8,
}

#[cfg(not(feature = "simple-band-compare"))]
#[derive(Clone, Copy)]
#[repr(C)]
struct Label {
    text: *const u8,
    x: i16,
    y: i16,
    style: u8,
}

#[cfg(not(feature = "simple-band-compare"))]
#[repr(C)]
struct Message {
    slot: Slot,
    label: Label,
}

#[repr(C)]
pub(in crate::app) struct Binding {
    pub(in crate::app) slot: Raw,
    pub(in crate::app) replay: Replay,
    pub(in crate::app) delivery: *mut Delivery,
}

#[repr(C)]
pub(in crate::app) struct Delivery {
    pub(in crate::app) visit: Use,
    pub(in crate::app) context: Raw,
    pub(in crate::app) out: Raw,
    pub(in crate::app) repeat: bool,
    pub(in crate::app) delivered: bool,
}

const _: () = assert!(size_of::<Binding>() == 12 && size_of::<Delivery>() == 16);

extern "C" {
    pub(in crate::app) fn xp_native_simple_current(slot: Raw) -> bool;
}

impl Binding {
    pub(in crate::app) unsafe fn deliver(
        mut self,
        screen: SimpleScreen,
        scene: &Scene<'_>,
        paint: &Paint,
        mut rows: Delivery,
    ) -> bool {
        self.delivery = &mut rows;
        // The delivery form never installs or returns an upload. The visitor
        // and the scene expire here, even when copying repeat operands fails.
        scene::xp_native_simple_band_prepare(
            screen,
            ptr::null(),
            0,
            &scene::wire(scene),
            paint,
            ptr::from_mut(&mut self).cast(),
        );
        rows.delivered
    }
}

#[cfg(not(feature = "simple-band-compare"))]
static CRASH: slot::Screen = slot::Screen {
    name: "Crash",
    replay: xp_crash_replay,
    window: Window::None,
    publish: Publish::Always,
};

#[cfg(not(feature = "simple-band-compare"))]
unsafe fn crash_leaf(services: &abi::Resources, labels: &Labels, handle: u32) -> Option<Leaf> {
    if valid(ptr::null_mut(), handle, 1) == 0 {
        return None;
    }
    Some(match handle {
        view::HEADER => Leaf::Header(Header {
            back: false,
            ..Header::titled(services.translate(STR_CRASH_TITLE).data)
        }),
        view::HINTS => {
            let blank = abi::Text::from_terminated(b"\0");
            Leaf::Footer {
                labels: [services.translate(STR_BACK), blank, blank, blank],
                mapped: false,
            }
        }
        handle => Leaf::Text(text(labels, handle)),
    })
}

/// Show the report. The record starts at `storage`, which the crash screen owns until exit.
/// A device without this picture cannot show why it restarted, so a refusal is fatal.
#[cfg(not(feature = "simple-band-compare"))]
#[inline(never)]
pub(super) unsafe fn crash(scene: &Scene<'_>, labels: &Labels, storage: Raw) {
    let Some(app) = crate::app::app() else {
        (XP_STARTUP.failed)()
    };
    let record = storage.cast::<Crash>();
    let describe = |handle| crash_leaf(app.resources, labels, handle);
    let Some(update) = slot::show(app, scene, &describe, None, storage.cast(), &CRASH) else {
        (XP_STARTUP.failed)()
    };
    (*record).panic = labels.panic;
    (app.resources.refresh)(Refresh::Fast as u8);
    drop(update);
}

// The renderer holds the render lock and pins the activity through the visit.
#[cfg(not(feature = "simple-band-compare"))]
#[no_mangle]
unsafe extern "C" fn xp_crash_replay(
    slot: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    _repeat: bool,
) -> bool {
    if slot.is_null() || visit.is_some() != out.is_null() || !xp_native_simple_current(slot) {
        return false;
    }
    let Some(app) = crate::app::app() else {
        return false;
    };
    let record = slot.cast::<Crash>();
    let reason = (*record).panic;
    let Some(mut report) = Report::allocate() else {
        return false;
    };
    let Some(layout) = report.prepare(app, reason) else {
        return false;
    };
    let Some(scene) = build(app, layout, &mut report.commands, &report.labels) else {
        return false;
    };
    let describe = |handle| crash_leaf(app.resources, &report.labels, handle);
    slot::replay(app, &scene, &describe, slot.cast(), visit, context, out)
}

// The record takes the place of the two commands of the message.
#[cfg(not(feature = "simple-band-compare"))]
const _: () = {
    assert!(size_of::<Message>() == size_of::<[Command; 2]>());
    assert!(align_of::<Message>() == align_of::<Command>());
};

#[cfg(not(feature = "simple-band-compare"))]
static MESSAGE: slot::Screen = slot::Screen {
    name: "FullScreenMessage",
    replay: xp_message_replay,
    window: Window::None,
    publish: Publish::Complete,
};

/// Lend a full-screen message to the panel. The activity owns `storage` and the
/// terminated text until it forgets the message, including during a sleep capture.
#[cfg(not(feature = "simple-band-compare"))]
#[inline(never)]
pub(in crate::app) unsafe fn message<'a>(
    app: &'static App,
    scene: &'a Scene<'_>,
    storage: *mut [Command; 2],
) -> Option<slot::Painted<'a>> {
    let [_, label] = scene.commands else {
        return None;
    };
    let mut layout = view::Layout::default();
    (XP_STARTUP.layout)(&mut layout);
    let end = usize::from(label.text_start) + usize::from(label.text_len);
    if label.kind != Kind::Text as u8
        || label.font != layout.title_font
        || scene.text.get(end) != Some(&0)
    {
        return None;
    }
    let text = scene.text.as_ptr().add(label.text_start.into());
    // The live scene has its text in the arena and no handle.
    let describe = |_| Leaf::label(text);
    let update = slot::show(app, scene, &describe, None, storage.cast(), &MESSAGE)?;
    ptr::addr_of_mut!((*storage.cast::<Message>()).label).write(Label {
        text,
        x: label.rect.x,
        y: label.rect.y,
        style: label.style,
    });
    Some(slot::Painted::Recorded { _update: update })
}

#[cfg(not(feature = "simple-band-compare"))]
#[no_mangle]
unsafe extern "C" fn xp_message_replay(
    slot: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if slot.is_null() || visit.is_some() != out.is_null() {
        return false;
    }
    let Some(app) = crate::app::app() else {
        return false;
    };
    let label = (*slot.cast::<Message>()).label;
    let mut layout = view::Layout::default();
    (XP_STARTUP.layout)(&mut layout);
    let commands = [
        Command {
            kind: Kind::Clear as u8,
            rect: layout.screen,
            paint: 1,
            ..Command::default()
        },
        Command {
            kind: Kind::TextHandle as u8,
            resource: 1,
            generation: 1,
            font: layout.title_font,
            style: label.style,
            rect: xp_ui::scene::Rect {
                x: label.x,
                y: label.y,
                ..Default::default()
            },
            ..Command::default()
        },
    ];
    let describe = |handle| Leaf::label(label.text).filter(|_| handle == 1);
    let slot = slot.cast::<Slot>();
    if repeat && !out.is_null() {
        let below = ptr::null_mut();
        return slot::copy(app, &commands, &describe, below, slot, None, context, out);
    }
    let scene = slot::scene(&commands);
    slot::replay(app, &scene, &describe, slot, visit, context, out)
}

extern "C" {
    /// Without a heading, forget the receipt in `layout`. Otherwise prepare the confirmation
    /// of the image viewer, which owns the returned frame. Null reports a refusal.
    pub(in crate::app) fn xp_native_dialog_begin(
        layout: Raw,
        heading: *const u8,
        body: *const u8,
        selection: u8,
        out: Raw,
    ) -> *const c_void;
}

#[cfg(not(feature = "simple-band-compare"))]
pub(in crate::app) mod dialog;
pub(in crate::app) mod menu;
