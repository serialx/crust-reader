//! The picture that a screen shows, recorded for a replay.
//!
//! A screen describes each handle of its commands with one leaf. The live picture, its
//! replay and its copy for sleep read the same leaves. The record of the picture lies in the
//! storage of the screen, and its address is the source of the renderer. So the screen calls
//! `withdraw` before that storage is used again or freed.
//!
//! A list keeps a `ShownList` and ends its `Update` with `finish`. The other screens keep a
//! `Slot`, which is empty while its `Loan` is on the panel, and the drop of the loan ends the
//! update. The caller holds the render lock, which pins the commands and the texts of the
//! leaves.
use super::{
    kept_list::{self, Detached},
    list::{
        layered::{self, Again, Below, Installed, Published, Style, Underlay, Window},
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
use core::{
    ffi::c_void,
    marker::PhantomData,
    mem::{size_of, ManuallyDrop, MaybeUninit},
    ptr,
};
use xp_ui::scene::{Command, Rect, Refresh, Scene};

extern crate alloc;
type Raw = *mut c_void;

/// The record of a shown picture.
#[repr(C)]
pub(in crate::app) struct Slot {
    source: Source,
    pub(in crate::app) receipt: Receipt,
    /// The battery and the clock in the header of the picture.
    pub(in crate::app) status: Option<HeaderSample>,
}
/// The record of a list. A replay can skip the pixel check of an equal signature.
#[repr(C)]
pub(in crate::app) struct ShownList {
    pub(in crate::app) slot: Slot,
    signature: u32,
}
// The former native receipt had the size of a slot.
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Slot>() == 52 && size_of::<ShownList>() == 56);

impl Slot {
    /// What the next screen needs to keep this picture.
    pub(in crate::app) fn memo(&self) -> Memo {
        Memo {
            receipt: self.receipt,
            signature: 0,
            sample: self.status,
        }
    }
    fn published(&mut self, signature: u32) -> Published<'_> {
        Published {
            source: (&raw const self.source).cast_mut().cast(),
            receipt: &mut self.receipt,
            signature,
            popups: true,
        }
    }
}
impl ShownList {
    pub(in crate::app) fn commands(&self) -> u16 {
        self.slot.receipt.commands
    }
}

/// The record of a shown picture, or the storage in which a screen keeps one.
///
/// # Safety
/// The source that the screen publishes starts in the extent.
pub(in crate::app) unsafe trait Record {
    /// The address and the bytes that can hold the source.
    ///
    /// # Safety
    /// `this` is valid. A record itself can be uninitialized.
    unsafe fn extent(this: *const Self) -> (*const u8, usize);
}
/// Records that start with the `Source` of their screen.
macro_rules! starts_with_source {
    ($($record:ty: $first:ident),+ $(,)?) => {$(
        const _: () = assert!(core::mem::offset_of!($record, $first) == 0);
        unsafe impl $crate::app::scene::shown_list::Record for $record {
            unsafe fn extent(this: *const Self) -> (*const u8, usize) {
                (this.cast(), core::mem::size_of::<Self>())
            }
        }
    )+};
}
pub(in crate::app) use starts_with_source;
starts_with_source!(Slot: source, ShownList: slot);
unsafe impl<R: Record> Record for MaybeUninit<R> {
    unsafe fn extent(this: *const Self) -> (*const u8, usize) {
        R::extent(this.cast())
    }
}
// These screens keep the record behind the commands of the picture, or in their place.
unsafe impl Record for [Command] {
    unsafe fn extent(this: *const Self) -> (*const u8, usize) {
        (this.cast(), this.len() * size_of::<Command>())
    }
}
unsafe impl<const N: usize> Record for [Command; N] {
    unsafe fn extent(this: *const Self) -> (*const u8, usize) {
        (this.cast(), size_of::<Self>())
    }
}

/// End the shown picture of `record`. Call this before the record is written again and
/// before its storage is freed. The picture of another screen stays.
#[inline(always)]
pub(in crate::app) fn withdraw<R: Record + ?Sized>(record: *const R) {
    extern "C" {
        fn xp_native_menu_forget(commands: *const Command, count: usize);
    }
    unsafe {
        let (start, bytes) = R::extent(record);
        xp_native_menu_forget(start.cast(), bytes.div_ceil(size_of::<Command>()))
    }
}

/// What the leaves of one screen read.
pub(in crate::app) trait Describe {
    /// Glyphs that a popup above the list can need.
    fn underlay(&self) -> Underlay {
        Underlay::Standard
    }
    /// None refuses the picture. The texts live until the next call or longer.
    unsafe fn leaf(&mut self, command: &Command) -> Option<Leaf>;
}
/// The leaf of a handle, for a screen that needs nothing else of a command.
pub(in crate::app) type Handles<'a> = &'a dyn Fn(u32) -> Option<Leaf>;

/// What a recorder reads: the leaves, and the status of the header that they draw.
trait Leaves: Sized {
    unsafe fn leaf(&mut self, command: &Command) -> Option<Leaf>;
    fn sample(&mut self) -> &mut Option<HeaderSample>;
    fn recorder(&mut self) -> Recorder {
        Recorder {
            context: ptr::from_mut(self).cast(),
            valid: Some(known),
            resource: Some(leaf::<Self>),
            preview: ptr::null_mut(),
        }
    }
}
struct Listed<'a, T> {
    screen: &'a mut T,
    sample: &'a mut Option<HeaderSample>,
}
impl<T: Describe> Leaves for Listed<'_, T> {
    #[inline(always)]
    unsafe fn leaf(&mut self, command: &Command) -> Option<Leaf> {
        self.screen.leaf(command)
    }
    fn sample(&mut self) -> &mut Option<HeaderSample> {
        self.sample
    }
}
/// It owns the sample. References here would make each replay of a `Slot` deeper.
struct ByHandle<'a> {
    describe: Handles<'a>,
    sample: Option<HeaderSample>,
}
impl Leaves for ByHandle<'_> {
    #[inline(always)]
    unsafe fn leaf(&mut self, command: &Command) -> Option<Leaf> {
        (self.describe)(command.resource)
    }
    fn sample(&mut self) -> &mut Option<HeaderSample> {
        &mut self.sample
    }
}
// An unknown handle has no leaf, which refuses the picture as well.
unsafe extern "C" fn known(_: Raw, handle: u32, generation: u32) -> bool {
    handle != 0 && generation == 1
}
unsafe extern "C" fn leaf<L: Leaves>(
    raw: Raw,
    plan: *mut Plan,
    command: &Command,
    clip: Rect,
    _: *const u8,
    _: usize,
) -> bool {
    let leaves = &mut *raw.cast::<L>();
    let Some(leaf) = leaves.leaf(command) else {
        return false;
    };
    leaves::draw(plan, command, clip, &leaf, leaves.sample())
}

fn style(screen: &impl Describe) -> Style {
    Style {
        underlay: screen.underlay(),
        ..Style::PLAIN
    }
}
/// A scene that its commands describe completely.
pub(in crate::app) fn scene(commands: &[Command]) -> Scene<'_> {
    Scene {
        commands,
        text: &[],
        interactions: &[],
        generation: 1,
        refresh: Refresh::None,
    }
}

/// What the end of an update does with a transfer that the panel did not take completely.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Publish {
    Complete,
    Always,
}

/// End an update after its refresh. A complete picture makes `slot` the source of the
/// screen. A list without a slot is shown, but not kept. `installed` is used up.
#[inline(never)]
unsafe fn end(
    installed: *mut Installed,
    slot: *mut Slot,
    signature: *mut u32,
    publish: Publish,
    name: &str,
) {
    let shown = installed.read().finish();
    if !slot.is_null() {
        (*slot).receipt = shown.receipt;
        if !signature.is_null() {
            signature.write(shown.signature);
        }
        if shown.complete || publish == Publish::Always {
            xp_native_source_publish(slot.cast());
        }
    }
    if let Some(app) = crate::app::app() {
        let text = format_args!("{name} bands={}", shown.bands);
        log::with_tail(app.epub, 2, b"FBF", text, &[]);
    }
}

/// A list on the loan of the panel, before its refresh ends.
pub(in crate::app) struct Update {
    installed: Installed,
    sample: Option<HeaderSample>,
}

/// Record the list and lend it to the panel. The caller refreshes, then calls `finish`.
/// `sample` is the status of a header that the panel shows already.
pub(in crate::app) unsafe fn install<T: Describe>(
    app: &'static App,
    commands: &[Command],
    screen: &mut T,
    mut sample: Option<HeaderSample>,
    window: Window,
) -> Option<Update> {
    let style = style(screen);
    let mut leaves = Listed {
        screen,
        sample: &mut sample,
    };
    let recorder = leaves.recorder();
    let installed = layered::prepare(
        app,
        &scene(commands),
        &recorder,
        style,
        window,
        ptr::null_mut(),
    )
    .ok()?;
    Some(Update { installed, sample })
}

impl Update {
    /// True means that a refresh of `region` is enough. `previous` is the digest that the
    /// shown list has around the same region.
    pub(in crate::app) unsafe fn progress(&mut self, region: Rect, previous: u32) -> bool {
        self.installed.progress(region, previous)
    }

    /// End the update after its refresh. A complete list becomes the source of the screen,
    /// if it has a slot.
    #[inline(never)]
    pub(in crate::app) unsafe fn finish(self, shown: *mut ShownList, source: Source, name: &str) {
        let mut installed = ManuallyDrop::new(self.installed);
        let mut signature = ptr::null_mut();
        if !shown.is_null() {
            shown.write(ShownList {
                slot: Slot {
                    source,
                    receipt: Receipt::default(),
                    status: self.sample,
                },
                signature: 0,
            });
            signature = &raw mut (*shown).signature;
        }
        end(
            &mut *installed,
            shown.cast(),
            signature,
            Publish::Complete,
            name,
        );
    }
}

/// How a screen with a `Slot` lends its picture.
pub(in crate::app) struct Screen {
    pub(in crate::app) name: &'static str,
    pub(in crate::app) replay: Replay,
    pub(in crate::app) window: Window,
    pub(in crate::app) publish: Publish,
}

/// A picture that is lent to the panel. The drop ends the update and publishes the record.
pub(in crate::app) struct Loan<'a> {
    installed: ManuallyDrop<Installed>,
    slot: *mut Slot,
    screen: &'static Screen,
    /// The panel reads these rows until the loan ends.
    _below: Option<Box<Detached>>,
    scene: PhantomData<&'a ()>,
}
impl Drop for Loan<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        let Screen { publish, name, .. } = *self.screen;
        unsafe {
            end(
                &mut *self.installed,
                self.slot,
                ptr::null_mut(),
                publish,
                name,
            )
        }
    }
}

/// Record a scene for `slot` and lend it to the panel. The record is empty until the
/// loan ends, also when this refuses. A scene without a clear needs rows below it.
///
/// # Safety
/// `slot` is writable and stays in place until it is withdrawn. The operands of the
/// recorder are lent for this call only.
#[inline(always)]
pub(in crate::app) unsafe fn open<'a>(
    app: &'static App,
    scene: &'a Scene<'_>,
    recorder: &Recorder,
    mut below: Option<Box<Detached>>,
    slot: *mut Slot,
    screen: &'static Screen,
) -> Option<Loan<'a>> {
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
    Some(Loan {
        installed: ManuallyDrop::new(installed),
        slot,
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
    describe: Handles<'_>,
    below: Option<Box<Detached>>,
    slot: *mut Slot,
    screen: &'static Screen,
) -> Option<Loan<'a>> {
    let mut leaves = ByHandle {
        describe,
        sample: None,
    };
    let recorder = leaves.recorder();
    let loan = open(app, scene, &recorder, below, slot, screen)?;
    (*slot).status = leaves.sample;
    Some(loan)
}

/// Let `capture` fill new rows for `Loan`.
pub(in crate::app) unsafe fn below(capture: impl FnOnce(Raw) -> bool) -> Option<Box<Detached>> {
    let mut rows = allocate(|rows: *mut Detached| rows.write(Detached::EMPTY))?;
    capture(ptr::from_mut(&mut *rows).cast()).then_some(rows)
}

/// The picture of a screen that also has a painter for a complete frame buffer.
pub(in crate::app) enum Painted<'a> {
    Recorded { _loan: Loan<'a> },
    Buffered { _painted: super::Painted<'a> },
}

/// The slot, if its picture is on the panel and the request is a visit or a copy.
pub(in crate::app) unsafe fn current<'a>(
    raw: Raw,
    visit: Use,
    out: Raw,
) -> Option<&'a mut ShownList> {
    (!raw.is_null() && visit.is_some() == out.is_null() && xp_native_simple_current(raw))
        .then(|| &mut *raw.cast())
}

/// `DetachedRows::forSleep`: sleep may own compact operands instead of pixels.
pub(in crate::app) unsafe fn for_sleep(out: Raw) -> bool {
    !out.is_null() && *out.cast::<bool>().add(1)
}

/// Record the picture of `receipt` again. Fails if the picture has changed.
#[inline(always)]
unsafe fn record<T: Describe>(
    app: &'static App,
    scene: &Scene<'_>,
    screen: &mut T,
    sample: &mut Option<HeaderSample>,
    receipt: &Receipt,
    signature: u32,
) -> Option<Again> {
    let style = style(screen);
    let mut leaves = Listed { screen, sample };
    let recorder = leaves.recorder();
    layered::reproduce(app, scene, &recorder, style, receipt, signature).ok()
}

/// Record the picture of a copy again, for a screen with its own `sleep_copy::Screen`.
pub(in crate::app) unsafe fn reproduce<T: Describe>(
    copy: &sleep_copy::Copy,
    commands: &[Command],
    screen: &mut T,
    mut sample: Option<HeaderSample>,
) -> Option<Again> {
    let scene = scene(commands);
    record(copy.app(), &scene, screen, &mut sample, copy.receipt(), 0)
}

/// Record the shown list again. `screen` can go before `lend`, which can be deep in the
/// stack of the visitor.
#[inline(never)]
pub(in crate::app) unsafe fn again<T: Describe>(
    app: &'static App,
    commands: &[Command],
    screen: &mut T,
    shown: &mut ShownList,
) -> Option<Again> {
    let Slot {
        status, receipt, ..
    } = &mut shown.slot;
    let scene = scene(commands);
    record(app, &scene, screen, status, receipt, shown.signature)
}

/// Lend the rows of `again` for one visit, or give them to `out`.
pub(in crate::app) unsafe fn lend(
    again: Again,
    shown: &mut ShownList,
    visit: Use,
    context: Raw,
    out: Raw,
) -> bool {
    let published = shown.slot.published(shown.signature);
    again.lend(published, visit, context, out).is_ok()
}

/// Record the picture of `slot` again and lend it. The visitor may change its popups.
///
/// # Safety
/// `slot` holds a published record.
#[inline(always)]
pub(in crate::app) unsafe fn replay(
    app: &'static App,
    scene: &Scene<'_>,
    describe: Handles<'_>,
    slot: *mut Slot,
    visit: Use,
    context: Raw,
    out: Raw,
) -> bool {
    let mut leaves = ByHandle {
        describe,
        sample: (*slot).status,
    };
    let recorder = leaves.recorder();
    layered::replay(
        app,
        scene,
        &recorder,
        Style::PLAIN,
        (*slot).published(0),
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
    describe: Handles<'_>,
    shown: &Memo,
    out: Raw,
) -> bool {
    let mut leaves = ByHandle {
        describe,
        sample: shown.sample,
    };
    let recorder = leaves.recorder();
    layered::reproduce(app, scene, &recorder, Style::PLAIN, &shown.receipt, 0)
        .and_then(|again| again.give(&shown.receipt, true, out))
        .is_ok()
}

/// Give `out` rows that own the commands and the leaves, so they can drop and repeat
/// their pixels.
#[inline(always)]
pub(in crate::app) unsafe fn copy<T: Describe>(
    app: &'static App,
    commands: &[Command],
    screen: &mut T,
    shown: &ShownList,
    first: First,
    out: Raw,
) -> bool {
    let Slot {
        receipt, status, ..
    } = &shown.slot;
    sleep_copy::described(
        app,
        commands,
        receipt,
        *status,
        screen.underlay(),
        first,
        out,
        &mut |command| screen.leaf(command),
    )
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
    describe: Handles<'_>,
) -> Option<Commands> {
    let mut copy = Commands::copy(commands, status)?;
    while let Some(handle) = copy.next().map(|c| c.resource) {
        copy.push(describe(handle)?)?;
    }
    Some(copy)
}

/// Copy the displayed picture of `slot` with its commands and leaves. The rows move out of
/// `below`, which can be null. A visitor gets the copied rows without popups.
///
/// # Safety
/// `slot` holds a record and `commands` made its picture.
#[inline(never)]
pub(in crate::app) unsafe fn copy_above(
    app: &'static App,
    scene: &[Command],
    describe: Handles<'_>,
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
