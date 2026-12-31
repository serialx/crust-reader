// SAFETY(unsafe_code): Only a locked producer prepares or withdraws an arena. Replay checks its live source before borrowing the owner.
//! Publish only after refresh. A replay or a suspended dialog can borrow
//! the receipt until its owner withdraws the full allocation.
use crate::app::presentation_source::xp_native_recorded_source;
use crate::app::settings::{painted::Arena, PaintedList};
use crate::{
    app::{
        app,
        epub::display::{Physical, Query},
        scene::list::{
            layered::{self, Again, Installed, Underlay, Window},
            layers::Refusal,
            leaves::{self, Custom},
            memo::Memo,
            sleep_copy, Replay, Use,
        },
        status_preview::Preview,
        App,
    },
    ui_plan::{Plan, Recorder},
};
use core::{ffi::c_void, marker::PhantomData, ptr, slice};
use xp_core::i18n::ids::STR_PREVIEW;
use xp_ui::ffi::SceneView;
use xp_ui::{
    scene::{Command, Rect, Refresh, Scene},
    settings::view::{HEADER, PREVIEW},
};

use crate::app::epub::children::list::HeaderSample;
use core::cell::Cell;
/// The operands of one recording.
pub(in crate::app) struct Labels<'a> {
    list: &'a PaintedList,
    /// The preview reads new samples after this recording.
    pub(in crate::app) live: bool,
    sample: Cell<Option<HeaderSample>>,
}

impl<'a> Labels<'a> {
    /// The locked producer sealed the prefix and descriptor, or loan
    /// proved their published source. Neither can change during this loan.
    unsafe fn new(list: &'a PaintedList, live: bool, sample: Option<HeaderSample>) -> Self {
        Self {
            list,
            live,
            sample: Cell::new(sample),
        }
    }

    pub(in crate::app) fn list(&self) -> &PaintedList {
        self.list
    }
}
/// The native probe exercises this same check before any pointer cast or write.
#[cfg(all(crust_shipping, target_pointer_width = "64"))]
#[no_mangle]
pub extern "C" fn crust_sim_settings_slot() {
    const _: () = assert!(!crate::fits::<Recorded, [Command; SLOTS]>());
    crate::require_slot::<Recorded, [Command; SLOTS]>("Settings.recorded");
}

type Raw = *mut c_void;

// Another screen can have a source without a callback, so this one may be null.
#[repr(C)]
struct Source {
    owner: Raw,
    replay: Option<Replay>,
}

#[repr(C)]
pub(in crate::app) struct Recorded {
    source: Source,
    memo: Memo,
    commands: *const Command,
    count: u16,
}

pub(in crate::app) const SLOTS: usize = 2;
pub(in crate::app) fn storage(commands: core::alloc::Layout) -> (core::alloc::Layout, usize) {
    crust_platform::display_storage::list::<Command, Recorded, SLOTS>(commands)
}

fn slot(commands: *mut Command, capacity: u16) -> Option<*mut Recorded> {
    if commands.is_null() || capacity as usize <= SLOTS {
        return None;
    }
    let layout = core::alloc::Layout::array::<Command>(capacity.into()).ok()?;
    let (allocation, offset) = storage(layout);
    let record = commands
        .cast::<u8>()
        .wrapping_add(offset)
        .cast::<Recorded>();
    (record.is_aligned() && offset.checked_add(size_of::<Recorded>())? <= allocation.size())
        .then_some(record)
}

/// A checked command prefix and, when there is room, its disjoint tail.
/// Even the no-record path keeps the arena borrowed until refresh.
struct PreparedSlot<'a> {
    tail: Option<ptr::NonNull<Recorded>>,
    arena: PhantomData<&'a mut Arena>,
}
impl<'a> PreparedSlot<'a> {
    fn new(arena: &'a mut Arena, view: &SceneView) -> Option<Self> {
        let start = arena.pointer();
        let capacity = arena.capacity();
        let used = usize::from(view.command_count);
        if start.is_null()
            || view.commands != start.cast_const()
            || !(1..=usize::from(capacity)).contains(&used)
            || view.text_len != 0
        {
            return None;
        }
        let tail = if used + SLOTS <= usize::from(capacity) {
            let record = slot(start, capacity)?;
            let end = start.wrapping_add(used).addr();
            if record.addr() < end
                || record.addr().checked_add(size_of::<Recorded>())?
                    > start.addr().checked_add(arena.allocation().size())?
            {
                return None;
            }
            Some(ptr::NonNull::new(record)?)
        } else {
            None
        };
        Some(Self {
            tail,
            arena: PhantomData,
        })
    }
}

pub(in crate::app) struct Upload<'a> {
    installed: Installed,
    slot: PreparedSlot<'a>,
    name: &'static str,
}
impl Upload<'_> {
    /// # Safety
    /// The caller still holds the render lock and has completed refresh.
    pub(in crate::app) unsafe fn finish(self) {
        let mut unused = Memo::default();
        let (memo, source) = match self.slot.tail {
            // SAFETY: Only prepare can create the upload. It initialized this
            // tail, whose arena could not be resized while we held the loan.
            Some(record) => (
                ptr::addr_of_mut!((*record.as_ptr()).memo),
                record.as_ptr().cast_const().cast(),
            ),
            None => (ptr::from_mut(&mut unused), ptr::null()),
        };
        Memo::finish(memo, self.installed, source, self.name);
    }
}

/// # Safety
/// The render owner lends a sealed descriptor and initialized commands.
/// Withdraw any previous source before preparing, changing or freeing them.
#[inline(never)]
pub(in crate::app) unsafe fn prepare<'arena>(
    app: &'static App,
    list: &mut PaintedList,
    view: &SceneView,
    arena: &'arena mut Arena,
) -> Option<Upload<'arena>> {
    list.commands = arena.pointer();
    list.capacity = arena.capacity();
    let slot = PreparedSlot::new(arena, view)?;
    let used = usize::from(view.command_count);
    if list.title.is_null() || (list.count != 0 && list.rows.is_null()) {
        return None;
    }
    if !list.remapped() {
        crate::app::buttons::map_labels(&mut *list.footer.as_mut_ptr().cast());
    }
    if let Some(record) = slot.tail {
        // SAFETY: The constructor checked room and disjointness. No reference
        // to the tail survives the call into layered recording.
        record.as_ptr().write(Recorded {
            source: Source {
                owner: ptr::from_mut(list).cast(),
                replay: Some(xp_recorded_list_replay),
            },
            memo: Memo::default(),
            commands: view.commands,
            count: view.command_count,
        });
    } else if app.epub.query(Query::Inverted) != 0 {
        return None;
    }
    let labels = Labels::new(list, true, None);
    let window = if list.preview.is_null() && slot.tail.is_some() {
        Window::Popups
    } else {
        Window::None
    };
    let mut installed = layered::prepare(
        app,
        &painted(slice::from_raw_parts(view.commands, used)),
        &labels.recorder(),
        labels.style(),
        window,
        ptr::null_mut(),
    )
    .ok()?;
    if let Some(record) = slot.tail {
        (*record.as_ptr()).memo.sample = labels.sample.get();
    }
    // A truncated list or a second font pass may have discarded the preview.
    if let Some(preview) = list.preview.as_mut() {
        if preview.sample() && !installed.renew() {
            return None;
        }
    }
    let name = if !list.preview.is_null() {
        "StatusBarSettings"
    } else if list.section != 0 {
        "Settings"
    } else {
        "BleSettings"
    };
    Some(Upload {
        installed,
        slot,
        name,
    })
}

fn painted(commands: &[Command]) -> Scene<'_> {
    Scene {
        commands,
        text: &[],
        interactions: &[],
        generation: 1,
        refresh: Refresh::None,
    }
}

impl Labels<'_> {
    fn recorder(&self) -> Recorder {
        Recorder {
            context: ptr::from_ref(self).cast_mut().cast(),
            valid: Some(xp_recorded_list_valid),
            resource: Some(xp_recorded_list_leaf),
            preview: ptr::null_mut(),
        }
    }
}

#[no_mangle]
extern "C" fn xp_recorded_list_valid(_: Raw, handle: u32, generation: u32) -> bool {
    generation == 1 && handle != 0
}

#[no_mangle]
unsafe extern "C" fn xp_recorded_list_leaf(
    raw: Raw,
    plan: *mut Plan,
    command: &Command,
    clip: Rect,
    _: *const u8,
    _: usize,
) -> bool {
    let labels = &*raw.cast::<Labels>();
    if labels.live {
        if let Some(preview) = labels.list.preview.as_mut() {
            match command.resource {
                // The header begins every recording pass.
                HEADER => preview.reset(),
                PREVIEW => {
                    let at = preview.place();
                    return caption(plan, command, clip, at) && preview.record(&mut *plan);
                }
                _ => {}
            }
        }
    }
    let Some(leaf) = labels.leaf(command) else {
        return false;
    };
    let mut sample = labels.sample.get();
    let drawn = leaves::draw(plan, command, clip, &leaf, &mut sample);
    labels.sample.set(sample);
    drawn
}

/// The label above the preview of the status bar.
unsafe fn caption(plan: *mut Plan, command: &Command, clip: Rect, at: (i16, i16)) -> bool {
    app().is_some_and(|app| {
        let text = app.resources.translate(STR_PREVIEW);
        leaves::line(plan, command, clip, at, text)
    })
}

/// Repeat a preview from its owner or from the bytes that a sleep copy holds.
#[no_mangle]
pub(in crate::app) unsafe extern "C" fn xp_recorded_list_preview(
    leaf: *const c_void,
    plan: Raw,
    command: &Command,
    clip: Rect,
) -> bool {
    let sample = (*leaf.cast::<Custom>()).text.data;
    let plan = plan.cast::<Plan>();
    caption(plan, command, clip, Preview::caption(sample)) && Preview::repeat(sample, &mut *plan)
}

/// Only loan constructs a view. The caller supplies a current source or
/// the suspended source saved by a dialog, never an arbitrary old address.
// A checked view of the in-place receipt. No copy of the descriptor,
// command slice or receipt has to travel down the replay stack.
#[repr(transparent)]
struct Published(Recorded);

// SAFETY: The caller must supply a live source under render exclusion and
// end the loan before that exclusion ends. Only raw addresses survive a call.
// parent checks identity before the dialog takes over and immediately drops
// the result. capture only reborrows the suspended parent for reading. The
// dialog holds its address, not a reference, and the sleep copy owns its
// bytes before returning. Neither path has an active visitor on this tail.
// xp_recorded_list_replay starts from the current source. Copy and rebuild
// finish their shared reads before lend borrows the memo to update popups.
// The visitor may render rows or another layer, but must not reenter replay
// on this same source while the memo is lent. The lock alone cannot prove
// this last condition for nested calls on the same task.
unsafe fn loan<'a>(source: *const Source, owner: Raw) -> Option<&'a mut Published> {
    if owner.is_null()
        || source.is_null()
        || (*source).owner != owner
        || !ptr::fn_addr_eq((*source).replay?, xp_recorded_list_replay as Replay)
    {
        return None;
    }
    let list = owner.cast::<PaintedList>();
    let record = slot((*list).commands, (*list).capacity)?;
    if record.cast_const().cast::<Source>() != source {
        return None;
    }
    let count = (*record).count;
    if (*record).commands != (*list).commands.cast_const()
        || count == 0
        || count as usize + SLOTS > (*list).capacity as usize
    {
        return None;
    }

    // SAFETY: A matching replay owns this initialized tail. The count leaves
    // the prefix disjoint from the receipt, including on a wide host.
    Some(&mut *record.cast::<Published>())
}

pub(in crate::app) unsafe fn parent(raw: *const c_void) -> *const c_void {
    let source = raw.cast::<Source>();
    if !source.is_null() && loan(source, (*source).owner).is_some() {
        raw
    } else {
        ptr::null()
    }
}

#[inline(never)]
unsafe fn copy(app: &'static App, picture: &Published, out: Raw) -> bool {
    let record = &picture.0;
    let labels = Labels::new(&*record.source.owner.cast(), false, None);
    let underlay = if labels.digits() {
        Underlay::StatusDigits
    } else {
        Underlay::Standard
    };
    sleep_copy::described(
        app,
        slice::from_raw_parts(record.commands, record.count.into()),
        &record.memo.receipt,
        record.memo.sample,
        underlay,
        sleep_copy::First::Now,
        out,
        &mut |command| labels.leaf(command),
    )
}

/// Copy the list below a dialog. The dialog keeps this list suspended while it is
/// shown, so the list need not be the source of the screen.
#[inline(never)]
pub(in crate::app) unsafe fn capture(source: *const c_void, out: Raw) -> bool {
    let source = source.cast::<Source>();
    if source.is_null() {
        return false;
    }
    match (app(), loan(source, (*source).owner)) {
        (Some(app), Some(record)) => copy(app, record, out),
        _ => false,
    }
}

#[no_mangle]
unsafe extern "C" fn xp_recorded_list_replay(
    owner: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if visit.is_some() != out.is_null() {
        return false;
    }
    let (Some(app), Some(record)) = (app(), loan(xp_native_recorded_source().cast(), owner)) else {
        return false;
    };
    // The repeat copy can fail before adoption. Fall back to a verified
    // single-use frame, with no refresh and no change of published source.
    if repeat && !out.is_null() && copy(app, record, out) {
        return true;
    }
    let Ok(again) = again(app, record) else {
        return false;
    };
    let source = ptr::from_mut(record).cast();
    again
        .lend(record.0.memo.published(source), visit, context, out)
        .is_ok()
}

#[inline(never)]
unsafe fn again(app: &'static App, picture: &Published) -> Result<Again, Refusal> {
    let record = &picture.0;
    let memo = &record.memo;
    let labels = Labels::new(&*record.source.owner.cast(), false, memo.sample);
    let commands = slice::from_raw_parts(record.commands, record.count.into());
    layered::reproduce(
        app,
        &painted(commands),
        &labels.recorder(),
        labels.style(),
        &memo.receipt,
        memo.signature,
    )
}
