//! The replay record of a displayed confirmation, interval or percent dialog.
//!
//! The dialog lends its utility layout to the record from publication until `begin`, or
//! until Percent forgets its command source. The saved commands, the suspended parent and
//! the label owner are borrowed under the render lock. A capture copies the commands and
//! labels before it returns.
use super::*;

const BODY: u32 = 2;

/// The activity that supplies the labels.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(in crate::app) enum Owner {
    Confirmation,
    Interval,
    Percent,
}

#[repr(C)]
pub(in crate::app) struct Shown {
    slot: Slot,
    commands: *const Command,
    parent: Raw,
    owner: Raw,
    count: u16,
    kind: Owner,
}
shown_list::starts_with_source!(Shown: slot);

/// Imports that already exist on the device: `xp_native_simple_current` and
/// `xp_native_dialog_begin`.
pub(in crate::app) trait Services {
    unsafe fn current(slot: Raw) -> bool;
    /// Keep the displayed delete question while the next screen opens. The body is copied.
    unsafe fn keep(slot: Raw, body: *const u8, selection: u8);
    /// Forget `slot` if it is displayed. Returns the displayed source when it is not `slot`.
    unsafe fn retire(slot: Raw) -> Raw;
    unsafe fn label(kind: Owner, owner: Raw, handle: u32) -> *const u8;
}

/// End the previous frame before its layout is overwritten. Returns the suspended parent
/// for the next frame, or the source of another screen that is displayed now.
/// `retiring` is the painted row of a delete confirmation that exits.
///
/// # Safety
/// The render lock is held. Only this dialog publishes `layout`.
pub(in crate::app) unsafe fn begin<S: Services>(layout: Raw, retiring: Option<u8>) -> Raw {
    if !S::current(layout) {
        return S::retire(layout);
    }
    let shown = layout.cast::<Shown>();
    let parent = (*shown).parent;
    if let Some(selection @ 0..=1) = retiring.filter(|_| parent.is_null()) {
        let body = S::label((*shown).kind, (*shown).owner, BODY);
        if !body.is_null() {
            S::keep(layout, body, selection);
        }
    }
    S::retire(layout);
    parent
}

/// The activity facts for one frame.
pub(in crate::app) struct Operands {
    pub kind: Owner,
    pub owner: Raw,
    /// A suspended list for an interval, the open reader for Percent.
    pub parent: Raw,
}

#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(size_of::<Shown>() <= size_of::<xp_ui::utility::Layout>());
    assert!(align_of::<Shown>() <= align_of::<xp_ui::utility::Layout>());
};

pub(in crate::app) struct Device;
mod kept;

impl Services for Device {
    unsafe fn current(slot: Raw) -> bool {
        xp_native_simple_current(slot)
    }
    unsafe fn keep(slot: Raw, body: *const u8, selection: u8) {
        kept::keep(slot, body, selection)
    }
    unsafe fn retire(slot: Raw) -> Raw {
        super::xp_native_dialog_begin(slot, ptr::null(), ptr::null(), 0, ptr::null_mut()).cast_mut()
    }
    unsafe fn label(kind: Owner, owner: Raw, handle: u32) -> *const u8 {
        crate::app::dialog::label(kind == Owner::Interval, owner, handle)
    }
}

extern "C" {
    /// Copy the suspended settings list `source` into the DetachedRows `out`.
    fn xp_native_dialog_underlay(source: *const c_void, out: Raw) -> bool;
}

/// The labels of the four buttons. The painter maps them to the current buttons and turns
/// the clip, because the hints of these screens always stand in portrait coordinates.
#[derive(Clone, Copy)]
#[repr(u32)]
pub(in crate::app) enum Hints {
    Back,
    Choices,
    Steps,
}
impl Hints {
    pub(in crate::app) fn leaf(self) -> Leaf {
        Leaf::Custom(Custom {
            draw: xp_utility_footer_leaf,
            text: abi::Text::from_bytes(&[]),
            words: [self as u32, 0],
        })
    }
}
#[no_mangle]
unsafe extern "C" fn xp_utility_footer_leaf(
    leaf: *const c_void,
    plan: Raw,
    _: &Command,
    clip: xp_ui::scene::Rect,
) -> bool {
    let Some(app) = crate::app::app() else {
        return false;
    };
    let services = app.resources;
    let word = (*leaf.cast::<Custom>()).words[0];
    let mut labels = [abi::Text::from_terminated(b"\0"); 4];
    labels[0] = services.translate(STR_BACK);
    if word != Hints::Back as u32 {
        labels[1] = services.translate(STR_SELECT);
        if word == Hints::Choices as u32 {
            labels[2] = services.translate(STR_DIR_UP);
            labels[3] = services.translate(STR_DIR_DOWN);
        } else {
            labels[2] = abi::Text::from_terminated(b"-\0");
            labels[3] = abi::Text::from_terminated(b"+\0");
        }
    }
    leaves::scoped(plan.cast(), None, || {
        crate::app::hints::paint(services, &labels, Some(clip))
    });
    true
}

unsafe fn leaf(facts: &Operands, handle: u32) -> Option<Leaf> {
    match facts.kind {
        Owner::Percent => crate::app::epub::percent_leaf(facts.owner, facts.parent, handle),
        Owner::Confirmation if handle == FOOTER => Some(Hints::Choices.leaf()),
        Owner::Interval if handle == FOOTER => Some(Hints::Steps.leaf()),
        kind => Leaf::label(Device::label(kind, facts.owner, handle)),
    }
}

#[inline(never)]
unsafe fn capture_parent(facts: &Operands, out: Raw, repeat: bool) -> bool {
    if facts.kind == Owner::Percent {
        crate::app::epub::percent_page(facts.parent, out, repeat)
    } else {
        xp_native_dialog_underlay(facts.parent, out)
    }
}

static DIALOG: shown_list::Screen = shown_list::Screen {
    name: "Dialog",
    replay: xp_dialog_replay,
    window: Window::None,
    publish: Publish::Complete,
};
static PERCENT: shown_list::Screen = shown_list::Screen {
    name: "Reader percent",
    ..DIALOG
};
static INTERVAL: shown_list::Screen = shown_list::Screen {
    name: "Floating interval",
    ..DIALOG
};

/// Lend the frame to the panel and record it in the layout. A floating dialog needs its
/// parent. The caller paints a complete frame buffer when this refuses.
///
/// # Safety
/// `layout` is exclusive, holds a `Shown` and is not displayed. All operands and the
/// commands stay valid until the layout is forgotten.
#[inline(never)]
pub(in crate::app) unsafe fn show<'a>(
    layout: Raw,
    scene: &'a Scene<'_>,
    mut facts: Operands,
) -> Option<shown_list::Loan<'a>> {
    let app = crate::app::app()?;
    let floating = scene.commands.first()?.kind != Kind::Clear as u8;
    let mut below = None;
    let mut screen = &DIALOG;
    if !floating {
        facts.parent = ptr::null_mut();
    } else if facts.parent.is_null() {
        return None;
    } else {
        below = Some(shown_list::below(|rows| {
            capture_parent(&facts, rows, false)
        })?);
        screen = if facts.kind == Owner::Percent {
            &PERCENT
        } else {
            &INTERVAL
        };
    }
    let shown = layout.cast::<Shown>();
    ptr::addr_of_mut!((*shown).commands).write(scene.commands.as_ptr());
    ptr::addr_of_mut!((*shown).parent).write(facts.parent);
    ptr::addr_of_mut!((*shown).owner).write(facts.owner);
    ptr::addr_of_mut!((*shown).count).write(scene.commands.len() as u16);
    ptr::addr_of_mut!((*shown).kind).write(facts.kind);
    let describe = |handle| leaf(&facts, handle);
    shown_list::show(app, scene, &describe, below, layout.cast(), screen)
}

// The parent is captured for repeated use whatever the caller asks.
#[no_mangle]
unsafe extern "C" fn xp_dialog_replay(
    slot: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    _: bool,
) -> bool {
    if slot.is_null() || visit.is_some() != out.is_null() {
        return false;
    }
    let Some(app) = crate::app::app() else {
        return false;
    };
    let shown = slot.cast::<Shown>();
    let facts = Operands {
        kind: (*shown).kind,
        owner: (*shown).owner,
        parent: (*shown).parent,
    };
    let mut below = Detached::EMPTY;
    let rows = ptr::from_mut(&mut below).cast();
    if !facts.parent.is_null() && !capture_parent(&facts, rows, true) {
        return false;
    }
    let commands = core::slice::from_raw_parts((*shown).commands, (*shown).count.into());
    let describe = |handle| leaf(&facts, handle);
    shown_list::copy_above(
        app,
        commands,
        &describe,
        rows,
        slot.cast(),
        visit,
        context,
        out,
    )
}
