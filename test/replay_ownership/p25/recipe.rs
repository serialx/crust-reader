//! The replay record of a displayed confirmation, interval or percent dialog.
//!
//! The dialog lends its utility layout to the record from publication until `begin`, or
//! until Percent forgets its command source. Native code owns only the receipt prefix.
//! The saved commands, the suspended parent and the label owner are borrowed under the
//! render lock. Repeated captures copy the commands and labels before they return.
use super::{
    scene::{Command, Kind},
    Delivery, Raw, Receipt, Replay, Use,
};
use core::{mem::offset_of, ptr};

const BODY: u32 = 2;
const KEY_DELETE: u32 = 41;
const KEY_FOOTER: u32 = 42;
const FOOTER: u32 = 1001;

/// The activity that supplies the labels. It selects one typed label function, so the
/// record stores no function pointer besides the receipt's replay.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Owner {
    Confirmation,
    Interval,
    Percent,
}

/// What the native list service does with the four labels of one resource.
#[repr(u8)]
pub enum Leaf {
    Refused,
    Text,
    DeleteIcon,
    /// Map the hints for the current buttons while painting.
    UtilityFooter,
    /// Map the hints when the leaf is described.
    ReaderFooter,
    /// Map the first two labels with the four directions of the keypad.
    KeypadFooter,
}

pub type Describe = unsafe extern "C" fn(Raw, u32, *mut [*const u8; 4]) -> Leaf;

/// Lent to the native presenter for one synchronous call. It is never stored.
#[repr(C)]
pub struct Binding {
    pub slot: Raw,
    pub replay: Replay,
    /// Null while installing. The delivery form neither installs nor returns a frame.
    pub delivery: *mut Delivery,
    pub parent: Raw,
    pub describe: Describe,
}

#[repr(C)]
pub struct Shown {
    receipt: Receipt,
    commands: *const Command,
    parent: Raw,
    owner: Raw,
    count: u16,
    kind: Owner,
}

/// The activity facts for one frame.
pub struct Operands {
    pub kind: Owner,
    pub owner: Raw,
    /// A suspended list for an interval, the open reader for Percent.
    pub parent: Raw,
}

/// Imports that already exist on the device: `xp_native_simple_band_prepare`,
/// `xp_native_simple_current` and `xp_native_dialog_begin`.
pub trait Services {
    const REPLAY: Replay;
    /// Rebuild the saved commands for the consumer in `args.delivery`.
    unsafe fn deliver(percent: bool, commands: *const Command, count: u16, args: &mut Binding);
    unsafe fn current(slot: Raw) -> bool;
    /// Forget `slot` if it is displayed. A body first hands the screen to the delete origin.
    /// Returns the displayed source when it is not `slot`.
    unsafe fn retire(slot: Raw, body: *const u8, selection: u8) -> Raw;
    unsafe fn label(kind: Owner, owner: Raw, parent: Raw, handle: u32) -> *const u8;
}

/// Record the frame in the layout and install it. The caller's `install` lends the scene,
/// its resources and the binding to the presenter, and falls back when that refuses.
///
/// # Safety
/// `layout` is exclusive, holds a `Shown` and is not displayed. All operands and the
/// commands stay valid until the layout is forgotten.
pub unsafe fn present<S: Services, R>(
    layout: Raw,
    commands: &[Command],
    facts: Operands,
    install: impl FnOnce(&mut Binding) -> R,
) -> R {
    let floating = commands
        .first()
        .is_some_and(|c| c.kind != Kind::Clear as u8);
    let parent = if floating {
        facts.parent
    } else {
        ptr::null_mut()
    };
    let shown = layout.cast::<Shown>();
    // Native placement initializes the receipt before it can reach the renderer.
    ptr::addr_of_mut!((*shown).commands).write(commands.as_ptr());
    ptr::addr_of_mut!((*shown).parent).write(parent);
    ptr::addr_of_mut!((*shown).owner).write(facts.owner);
    ptr::addr_of_mut!((*shown).count).write(commands.len() as u16);
    ptr::addr_of_mut!((*shown).kind).write(facts.kind);
    install(&mut Binding {
        slot: layout,
        replay: S::REPLAY,
        delivery: ptr::null_mut(),
        parent,
        describe: describe::<S>,
    })
}

/// The parent is always captured for repeated use, also for a live visitor.
///
/// # Safety
/// The render lock is held and `slot` holds an unforgotten record.
pub unsafe fn replay<S: Services>(slot: Raw, visit: Use, context: Raw, out: Raw) -> bool {
    if slot.is_null() || visit.is_some() != out.is_null() {
        return false;
    }
    let shown = slot.cast::<Shown>();
    let mut rows = Delivery {
        visit,
        context,
        out,
        repeat: true,
        delivered: false,
    };
    let mut args = Binding {
        slot,
        replay: S::REPLAY,
        delivery: &mut rows,
        parent: (*shown).parent,
        describe: describe::<S>,
    };
    S::deliver(
        (*shown).kind == Owner::Percent,
        (*shown).commands,
        (*shown).count,
        &mut args,
    );
    rows.delivered
}

unsafe extern "C" fn describe<S: Services>(
    slot: Raw,
    resource: u32,
    labels: *mut [*const u8; 4],
) -> Leaf {
    let shown = slot.cast::<Shown>();
    let (kind, owner, parent) = ((*shown).kind, (*shown).owner, (*shown).parent);
    let labels = &mut *labels;
    let percent = kind == Owner::Percent;
    if percent && resource == KEY_DELETE {
        return Leaf::DeleteIcon;
    }
    let keypad = percent && resource == KEY_FOOTER;
    if !keypad && resource != FOOTER {
        labels[0] = S::label(kind, owner, parent, resource);
        return if labels[0].is_null() {
            Leaf::Refused
        } else {
            Leaf::Text
        };
    }
    for (hint, label) in (FOOTER..).zip(labels.iter_mut()) {
        *label = S::label(kind, owner, parent, hint);
    }
    if keypad {
        Leaf::KeypadFooter
    } else if percent {
        Leaf::ReaderFooter
    } else {
        Leaf::UtilityFooter
    }
}

/// End the previous frame before its layout is overwritten. Returns the suspended parent
/// for the next frame, or the source of another screen that is displayed now.
/// `retiring` is the painted row of a delete confirmation that exits.
///
/// # Safety
/// The render lock is held. Only this dialog publishes `layout`.
pub unsafe fn begin<S: Services>(layout: Raw, retiring: Option<u8>) -> Raw {
    let selection = retiring.unwrap_or(u8::MAX);
    if !S::current(layout) {
        return S::retire(layout, ptr::null(), selection);
    }
    let shown = layout.cast::<Shown>();
    let parent = (*shown).parent;
    let mut body = ptr::null();
    if selection <= 1 && parent.is_null() {
        body = S::label((*shown).kind, (*shown).owner, ptr::null_mut(), BODY);
    }
    S::retire(layout, body, selection);
    parent
}

// The device facts hold with 4-byte pointers. device.rs compiles them for the C3.
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(size_of::<Shown>() == 68 && align_of::<Shown>() == 4);
    assert!(offset_of!(Shown, receipt) == 0 && offset_of!(Shown, commands) == 52);
    assert!(size_of::<Binding>() == 20 && offset_of!(Binding, parent) == 12);
    assert!(size_of::<Delivery>() == 16);
};
#[cfg(target_pointer_width = "64")]
const _: () = assert!(offset_of!(Shown, receipt) == 0 && offset_of!(Binding, parent) == 24);
