//! The picture record that a screen keeps in its own storage.
//!
//! The screen opens an update, publishes its hits, refreshes and drops the update. A
//! complete picture then becomes the source of the renderer. The renderer compares the
//! address of the record, so the screen forgets it before the storage is used again.
//! A screen gives one leaf for each handle of its commands. The live picture, its
//! replay and the copy for sleep use the same leaves. The caller holds the render lock.
use super::{
    kept_list::{self, Detached},
    list::{
        layered::{self, Below, Installed, Published, Style, Window},
        layers::Receipt,
        leaves::{self, Leaf},
        memo::Memo,
        sleep_copy::{self, Commands, First},
        xp_native_source_publish, Replay, Use,
    },
};
use crate::{
    app::{
        epub::{book_owner::log, children::list::HeaderSample},
        presentation_source::Source,
        stable_owner::allocate,
        startup::replay::xp_native_simple_current,
        App,
    },
    ui_plan::{Plan, Recorder},
};
use alloc::boxed::Box;
use core::{ffi::c_void, marker::PhantomData, ptr};
use xp_ui::scene::{Command, Rect, Refresh, Scene};

extern crate alloc;
type Raw = *mut c_void;

#[repr(C)]
pub(in crate::app) struct Slot {
    source: Source,
    pub(in crate::app) receipt: Receipt,
    /// The battery and the clock in the header of the picture.
    pub(in crate::app) status: Option<HeaderSample>,
}
impl Slot {
    /// What the next screen needs to keep this picture.
    pub(in crate::app) fn memo(&self) -> Memo {
        Memo {
            receipt: self.receipt,
            signature: 0,
            sample: self.status,
        }
    }
}
// The former native receipt had this size.
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Slot>() <= 52 && align_of::<Slot>() == 4);

/// What the end of an update does with a transfer that the panel did not take completely.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Publish {
    Complete,
    Always,
}

pub(in crate::app) struct Screen {
    pub(in crate::app) name: &'static str,
    pub(in crate::app) replay: Replay,
    pub(in crate::app) window: Window,
    pub(in crate::app) publish: Publish,
}

/// The leaf of a handle, or `None` if the screen does not have it.
pub(in crate::app) type Describe<'a> = &'a dyn Fn(u32) -> Option<Leaf>;

struct Leaves<'a> {
    describe: Describe<'a>,
    status: Option<HeaderSample>,
}
impl Leaves<'_> {
    fn recorder(&mut self) -> Recorder {
        Recorder {
            context: ptr::from_mut(self).cast(),
            valid: Some(xp_slot_valid),
            resource: Some(xp_slot_leaf),
            preview: ptr::null_mut(),
        }
    }
}
unsafe extern "C" fn xp_slot_valid(context: Raw, handle: u32, generation: u32) -> bool {
    generation == 1 && ((*context.cast::<Leaves<'_>>()).describe)(handle).is_some()
}
unsafe extern "C" fn xp_slot_leaf(
    context: Raw,
    plan: *mut Plan,
    command: &Command,
    clip: Rect,
    _: *const u8,
    _: usize,
) -> bool {
    let this = &mut *context.cast::<Leaves<'_>>();
    let Some(leaf) = (this.describe)(command.resource) else {
        return false;
    };
    leaves::draw(plan, command, clip, &leaf, &mut this.status)
}

/// A picture that is lent to the panel. The drop ends the loan and publishes the record.
pub(in crate::app) struct Update<'a> {
    installed: Option<Installed>,
    slot: *mut Slot,
    app: &'static App,
    screen: &'static Screen,
    /// The panel reads these rows until the loan ends.
    _below: Option<Box<Detached>>,
    scene: PhantomData<&'a ()>,
}

/// Record a scene for `slot` and lend it to the panel. The record is empty until the
/// update ends, also when this refuses. A scene without a clear needs rows below it.
///
/// # Safety
/// `slot` is writable and stays in place until it is forgotten. The operands of the
/// recorder are lent for this call only.
#[inline(always)]
pub(in crate::app) unsafe fn open<'a>(
    app: &'static App,
    scene: &'a Scene<'_>,
    recorder: &Recorder,
    mut below: Option<Box<Detached>>,
    slot: *mut Slot,
    screen: &'static Screen,
) -> Option<Update<'a>> {
    slot.write(Slot {
        source: Source {
            owner: slot.cast(),
            replay: screen.replay,
        },
        receipt: Receipt::default(),
        status: None,
    });
    let style = Style {
        below: below
            .as_mut()
            .and_then(|rows| Below::new(ptr::from_mut(&mut **rows).cast())),
        ..Style::PLAIN
    };
    let installed =
        layered::prepare(app, scene, recorder, style, screen.window, ptr::null_mut()).ok()?;
    Some(Update {
        installed: Some(installed),
        slot,
        app,
        screen,
        _below: below,
        scene: PhantomData,
    })
}

/// `open` for a screen that names its leaves.
#[inline(always)]
pub(in crate::app) unsafe fn show<'a>(
    app: &'static App,
    scene: &'a Scene<'_>,
    describe: Describe<'_>,
    below: Option<Box<Detached>>,
    slot: *mut Slot,
    screen: &'static Screen,
) -> Option<Update<'a>> {
    let mut leaves = Leaves {
        describe,
        status: None,
    };
    let recorder = leaves.recorder();
    let update = open(app, scene, &recorder, below, slot, screen)?;
    (*slot).status = leaves.status;
    Some(update)
}

/// Let `capture` fill new rows for `Update`.
pub(in crate::app) unsafe fn below(capture: impl FnOnce(Raw) -> bool) -> Option<Box<Detached>> {
    let mut rows = allocate(|rows: *mut Detached| rows.write(Detached::EMPTY))?;
    capture(ptr::from_mut(&mut *rows).cast()).then_some(rows)
}

/// The picture of a screen that also has a painter for a complete frame buffer.
pub(in crate::app) enum Painted<'a> {
    Recorded { _update: Update<'a> },
    Buffered { _painted: super::Painted<'a> },
}

impl Drop for Update<'_> {
    #[inline(never)]
    fn drop(&mut self) {
        let Some(installed) = self.installed.take() else {
            return;
        };
        unsafe {
            let shown = installed.finish();
            (*self.slot).receipt = shown.receipt;
            if shown.complete || self.screen.publish == Publish::Always {
                xp_native_source_publish(self.slot.cast());
            }
            log::with_tail(
                self.app.epub,
                2,
                b"FBF",
                format_args!("{} bands={}", self.screen.name, shown.bands),
                &[],
            );
        }
    }
}

/// Record the displayed scene again and lend it. The visitor may change its popups.
///
/// # Safety
/// `slot` holds a published record.
#[inline(always)]
pub(in crate::app) unsafe fn replay(
    app: &'static App,
    scene: &Scene<'_>,
    describe: Describe<'_>,
    slot: *mut Slot,
    visit: Use,
    context: Raw,
    out: Raw,
) -> bool {
    let mut leaves = Leaves {
        describe,
        status: (*slot).status,
    };
    let published = Published {
        source: ptr::addr_of!((*slot).source).cast(),
        receipt: &mut (*slot).receipt,
        signature: 0,
        popups: true,
    };
    let recorder = leaves.recorder();
    layered::replay(
        app,
        scene,
        &recorder,
        Style::PLAIN,
        published,
        visit,
        context,
        out,
    )
    .is_ok()
}

/// Record the scene of a kept picture again and give its rows to `out`.
///
/// # Safety
/// `out` is an empty DetachedRows.
#[inline(always)]
pub(in crate::app) unsafe fn repeat(
    app: &'static App,
    scene: &Scene<'_>,
    describe: Describe<'_>,
    shown: &Memo,
    out: Raw,
) -> bool {
    let mut leaves = Leaves {
        describe,
        status: shown.sample,
    };
    let recorder = leaves.recorder();
    layered::reproduce(app, scene, &recorder, Style::PLAIN, &shown.receipt, 0)
        .and_then(|again| again.give(&shown.receipt, true, out))
        .is_ok()
}

static COPY: sleep_copy::Screen = sleep_copy::Screen {
    record: xp_slot_copy_record,
    destroy: xp_slot_copy_destroy,
};
#[no_mangle]
unsafe extern "C" fn xp_slot_copy_record(copy: *const c_void, out: Raw) {
    let (copy, commands) = sleep_copy::value::<Commands>(copy);
    *out.cast() = commands.reproduce(copy, Style::PLAIN).ok();
}
#[no_mangle]
unsafe extern "C" fn xp_slot_copy_destroy(copy: Raw) {
    sleep_copy::destroy::<Commands>(copy)
}

#[inline(never)]
unsafe fn commands(
    commands: &[Command],
    status: Option<HeaderSample>,
    describe: Describe<'_>,
) -> Option<Commands> {
    let mut copy = Commands::copy(commands, status)?;
    while let Some(handle) = copy.next().map(|c| c.resource) {
        copy.push(describe(handle)?)?;
    }
    Some(copy)
}

/// Copy the displayed picture with its commands and leaves. The rows move out of
/// `below`, which can be null. A visitor gets the copied rows without popups.
///
/// # Safety
/// `slot` holds a record and `commands` made its picture.
#[inline(never)]
pub(in crate::app) unsafe fn copy(
    app: &'static App,
    scene: &[Command],
    describe: Describe<'_>,
    below: Raw,
    slot: *mut Slot,
    visit: Use,
    context: Raw,
    out: Raw,
) -> bool {
    if !xp_native_simple_current(slot.cast()) {
        return false;
    }
    let (receipt, status) = (&(*slot).receipt, (*slot).status);
    deliver(visit, context, out, |rows| {
        sleep_copy::capture(app, &COPY, receipt, below, First::Now, rows, || {
            commands(scene, status, describe)
        })
    })
}

/// Let `capture` fill new rows. Then lend them to `visit` or move them to `out`.
#[inline(always)]
pub(in crate::app) unsafe fn deliver(
    visit: Use,
    context: Raw,
    out: Raw,
    capture: impl FnOnce(Raw) -> bool,
) -> bool {
    let mut rows = Detached::EMPTY;
    capture(ptr::from_mut(&mut rows).cast()) && kept_list::deliver(rows, visit, context, out)
}

/// A scene that its saved commands describe completely.
pub(in crate::app) fn scene(commands: &[Command]) -> Scene<'_> {
    Scene {
        commands,
        text: &[],
        interactions: &[],
        generation: 1,
        refresh: Refresh::None,
    }
}
