//! A simple screen lends its rebuilt scene to the same list recorder as the
//! initial upload. Only the list service touches the native receipt prefix.
use super::*;
use scene::list::{Replay, Use};
use xp_ui::scene::{Kind, Scene};

type Raw = *mut c_void;
pub(in crate::app) type Receipt = [MaybeUninit<u32>; 13];

#[repr(C)]
struct Qr {
    receipt: Receipt,
    commands: *const [Command; 4],
    payload: abi::Text,
}

#[repr(C)]
struct QrLabels {
    title: *const u8,
    back: *const u8,
    payload: abi::Text,
}

#[repr(C)]
struct Crash {
    receipt: Receipt,
    panic: *const u8,
}

#[derive(Clone, Copy)]
#[repr(C)]
struct Label {
    text: *const u8,
    x: i16,
    y: i16,
    style: u8,
}

#[repr(C)]
struct Message {
    receipt: Receipt,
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

const _: () = {
    assert!(size_of::<Qr>() == 64 && size_of::<QrLabels>() == 16);
    assert!(size_of::<Qr>() <= size_of::<xp_ui::utility::Layout>());
    assert!(align_of::<Qr>() <= align_of::<xp_ui::utility::Layout>());
    assert!(size_of::<Crash>() == 56 && size_of::<Message>() == size_of::<[Command; 2]>());
    assert!(align_of::<Message>() == align_of::<Command>() && align_of::<Crash>() == 4);
    assert!(size_of::<Binding>() == 12 && size_of::<Delivery>() == 16);
};

extern "C" {
    pub(in crate::app) fn xp_native_simple_current(slot: Raw) -> bool;
}

impl Binding {
    // The activity lends all four commands and the payload until it forgets
    // the layout. Native placement initializes only the receipt prefix.
    pub(in crate::app) unsafe fn qr(
        slot: Raw,
        commands: &[Command; 4],
        payload: abi::Text,
    ) -> Self {
        let qr = slot.cast::<Qr>();
        ptr::addr_of_mut!((*qr).commands).write(commands);
        ptr::addr_of_mut!((*qr).payload).write(payload);
        Self::qr_binding(slot)
    }

    fn qr_binding(slot: Raw) -> Self {
        Self {
            slot,
            replay: xp_qr_replay,
            delivery: ptr::null_mut(),
        }
    }

    pub(super) fn crash(slot: Raw) -> Self {
        Self {
            slot,
            replay: xp_crash_replay,
            delivery: ptr::null_mut(),
        }
    }

    pub(in crate::app) fn message(slot: *mut [Command; 2]) -> Self {
        Self {
            slot: slot.cast(),
            replay: xp_message_replay,
            delivery: ptr::null_mut(),
        }
    }

    // Called only after admission validates the two commands. The activity
    // owns the terminated text until forget_message, including during sleep capture.
    pub(in crate::app) unsafe fn remember(&self, scene: &Scene<'_>) {
        let c = scene.commands[1];
        ptr::addr_of_mut!((*self.slot.cast::<Message>()).label).write(Label {
            text: scene.text.as_ptr().add(c.text_start.into()),
            x: c.rect.x,
            y: c.rect.y,
            style: c.style,
        });
    }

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

// The renderer holds the render lock and pins the activity through the visit.
// Read only the saved operands before reentry: popup submission can mutate the receipt.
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
    let reason = (*slot.cast::<Crash>()).panic;
    let Some(mut report) = Report::allocate() else {
        return false;
    };
    let Some(layout) = report.prepare(app, reason) else {
        return false;
    };
    let Some(scene) = build(app, layout, &mut report.commands, &report.labels) else {
        return false;
    };
    Binding::crash(slot).deliver(
        SimpleScreen::Crash,
        &scene,
        &report.labels.paint(),
        Delivery {
            visit,
            context,
            out,
            repeat: false,
            delivered: false,
        },
    )
}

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
    let scene = Scene {
        commands: &commands,
        text: &[],
        interactions: &[],
        generation: 1,
        refresh: Refresh::None,
    };
    let paint = Paint {
        context: label.text.cast_mut().cast(),
        clear: None,
        text: None,
        resource_valid: None,
        resource: None,
    };
    Binding::message(slot.cast()).deliver(
        SimpleScreen::Message,
        &scene,
        &paint,
        Delivery {
            visit,
            context,
            out,
            repeat: repeat && !out.is_null(),
            delivered: false,
        },
    )
}

// Both live and detached reads require the displayed receipt. The sleep list
// copies the labels and exact payload bytes before visiting or transferring it.
#[no_mangle]
unsafe extern "C" fn xp_qr_replay(
    slot: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    _repeat: bool,
) -> bool {
    use xp_ui::utility::{FOOTER, HEADER, QR};

    if slot.is_null() || visit.is_some() != out.is_null() || !xp_native_simple_current(slot) {
        return false;
    }
    let qr = slot.cast::<Qr>();
    let commands = &*(*qr).commands;
    let payload = (*qr).payload;
    if commands[0].kind != Kind::Clear as u8
        || commands[1..]
            .iter()
            .zip([HEADER, QR, FOOTER])
            .any(|(c, id)| c.kind != Kind::Bitmap as u8 || c.resource != id || c.generation != 1)
    {
        return false;
    }
    let Some(app) = crate::app::app() else {
        return false;
    };
    let mut labels = QrLabels {
        title: app.resources.translate(STR_DISPLAY_QR).data,
        back: app.resources.translate(STR_BACK).data,
        payload,
    };
    let scene = Scene {
        commands,
        text: &[],
        interactions: &[],
        generation: 1,
        refresh: Refresh::None,
    };
    let paint = Paint {
        context: ptr::from_mut(&mut labels).cast(),
        clear: None,
        text: None,
        resource_valid: None,
        resource: None,
    };
    Binding::qr_binding(slot).deliver(
        SimpleScreen::Qr,
        &scene,
        &paint,
        Delivery {
            visit,
            context,
            out,
            repeat: false,
            delivered: false,
        },
    )
}

pub(in crate::app) mod dialog;
pub(in crate::app) mod menu;
