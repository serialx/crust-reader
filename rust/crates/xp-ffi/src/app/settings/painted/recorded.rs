//! The painted Settings lists as Rust lists. A list lends the unused end of its command
//! arena until the activity forgets the source.
use super::{PaintedList, SceneView};
use crate::app::presentation_source::xp_native_recorded_source;
use crate::{
    app::{
        abi, app,
        epub::{
            children::list::HeaderSample,
            display::{Physical, Query},
        },
        icons,
        scene::list::{
            layered::{self, Again, Installed, Style, Underlay, Window},
            layers::Refusal,
            leaves::{self, Custom, Header, Leaf},
            memo::Memo,
            sleep_copy, Replay, Use,
        },
        status_preview::Preview,
        App,
    },
    ui_plan::{Plan, Recorder},
};
use core::{
    cell::Cell,
    ffi::{c_void, CStr},
    ptr, slice,
};
use xp_core::i18n::ids::STR_PREVIEW;
use xp_ui::{
    reader_chrome::runtime::RowSlot,
    scene::{Command, Kind, Rect, Refresh, Scene},
    settings::view::{FOOTER, HEADER, PREVIEW},
};

type Raw = *mut c_void;

const CAPTIONS: u32 = 0x8000_0004;

// Another screen can have a source without a callback, so this one may be null.
#[repr(C)]
struct Source {
    owner: Raw,
    replay: Option<Replay>,
}

#[repr(C)]
struct Recorded {
    source: Source,
    memo: Memo,
    commands: *const Command,
    count: u16,
}

const SLOTS: usize = 2;
#[cfg(any(not(crust_shipping), target_pointer_width = "32"))]
const _: () = {
    assert!(size_of::<Source>() == 8);
    assert!(size_of::<Recorded>() <= SLOTS * size_of::<Command>());
    assert!(align_of::<Recorded>() <= align_of::<Command>());
};

fn slot(commands: *mut Command, capacity: u16) -> Option<*mut Recorded> {
    #[cfg(all(crust_shipping, target_pointer_width = "64"))]
    crust_sim_settings_slot();
    if commands.is_null() || capacity as usize <= SLOTS {
        return None;
    }
    Some(commands.wrapping_add(capacity as usize - SLOTS).cast())
}

/// A list on the panel. Without a record it is shown, but no screen can repeat it.
pub(super) struct Upload {
    installed: Installed,
    record: *mut Recorded,
    name: &'static str,
}
impl Upload {
    /// End the update after its refresh.
    pub(super) unsafe fn finish(self) {
        let mut unused = Memo::default();
        let memo = if self.record.is_null() {
            &mut unused
        } else {
            ptr::addr_of_mut!((*self.record).memo)
        };
        let source = self.record.cast_const().cast();
        Memo::finish(memo, self.installed, source, self.name);
    }
}

/// Record a list and lend it to the panel.
#[inline(never)]
pub(super) unsafe fn prepare(
    app: &'static App,
    list: &mut PaintedList,
    view: &SceneView,
) -> Option<Upload> {
    let used = usize::from(view.command_count);
    if list.commands.is_null()
        || view.commands != list.commands.cast_const()
        || !(1..=usize::from(list.capacity)).contains(&used)
        || view.text_len != 0
        || list.title.is_null()
        || (list.count != 0 && list.rows.is_null())
    {
        return None;
    }
    if list.remap_captions.is_null() {
        crate::app::buttons::map_labels(&mut *list.footer.as_mut_ptr().cast());
    }
    let mut record = ptr::null_mut::<Recorded>();
    if used + SLOTS <= usize::from(list.capacity) {
        record = slot(list.commands, list.capacity)?;
        record.write(Recorded {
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
    let window = if list.preview.is_null() && !record.is_null() {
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
    if !record.is_null() {
        (*record).memo.sample = labels.sample.get();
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
        record,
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

/// The operands of one recording.
struct Labels<'a> {
    list: &'a PaintedList,
    /// The preview reads new samples after this recording.
    live: bool,
    sample: Cell<Option<HeaderSample>>,
}

impl<'a> Labels<'a> {
    fn new(list: &'a PaintedList, live: bool, sample: Option<HeaderSample>) -> Self {
        Self {
            list,
            live,
            sample: Cell::new(sample),
        }
    }

    fn recorder(&self) -> Recorder {
        Recorder {
            context: ptr::from_ref(self).cast_mut().cast(),
            valid: Some(xp_recorded_list_valid),
            resource: Some(xp_recorded_list_leaf),
            preview: ptr::null_mut(),
        }
    }

    unsafe fn digits(&self) -> bool {
        self.list.preview.as_ref().is_some_and(Preview::digits)
    }

    unsafe fn style(&self) -> Style {
        let underlay = if !self.live && self.digits() {
            Underlay::StatusDigits
        } else if self.list.section != 0 {
            Underlay::Settings
        } else {
            Underlay::Standard
        };
        Style {
            underlay,
            ..Style::PLAIN
        }
    }

    #[inline(never)]
    unsafe fn leaf(&self, command: &Command) -> Option<Leaf> {
        let list = self.list;
        match command.resource {
            HEADER => {
                return (!list.title.is_null()).then(|| {
                    Leaf::Header(Header {
                        trailing: list.trailing.cast(),
                        ..Header::titled(list.title.cast())
                    })
                })
            }
            FOOTER => {
                return Some(Leaf::Footer {
                    labels: list
                        .footer
                        .map(|p| abi::Text::from_bytes(CStr::from_ptr(p).to_bytes())),
                    mapped: true,
                })
            }
            PREVIEW if !list.preview.is_null() => {
                return Some(Leaf::Custom(Custom {
                    draw: xp_recorded_list_preview,
                    text: abi::Text {
                        data: list.preview.cast_const().cast(),
                        len: Preview::SAMPLE_BYTES,
                    },
                    words: [0; 2],
                }))
            }
            id @ CAPTIONS..=0x8000_0007 if !list.remap_captions.is_null() => {
                let label = (*list.remap_captions).labels[(id - CAPTIONS) as usize];
                return (!label.is_null()).then_some(Leaf::Caption {
                    label: label.cast(),
                    trailing: ptr::null(),
                    help: id != CAPTIONS,
                });
            }
            _ => {}
        }
        let (index, slot) = RowSlot::decode(command.resource)?;
        if index >= list.count {
            return None;
        }
        let row = &*list.rows.add(index.into());
        match slot {
            RowSlot::Label => Leaf::label(row.label.cast()),
            RowSlot::Subtitle => Leaf::label(row.subtitle.cast()),
            RowSlot::Value => Leaf::label(row.value.cast()),
            RowSlot::Icon => {
                let icon = (row.icon as usize).checked_sub(1).filter(|&i| i < 6)?;
                (command.kind == Kind::Bitmap as u8).then(|| Leaf::Icon {
                    bits: icons::settings_bits(icon),
                    size: 32,
                    scene_clip: false,
                })
            }
        }
    }
}

#[no_mangle]
unsafe extern "C" fn xp_recorded_list_valid(_: Raw, handle: u32, generation: u32) -> bool {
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
unsafe extern "C" fn xp_recorded_list_preview(
    leaf: *const c_void,
    plan: Raw,
    command: &Command,
    clip: Rect,
) -> bool {
    let sample = (*leaf.cast::<Custom>()).text.data;
    let plan = plan.cast::<Plan>();
    caption(plan, command, clip, Preview::caption(sample)) && Preview::repeat(sample, &mut *plan)
}

// Check the common source pair before reading either the owner or the tail.
// A suspended dialog parent need not be the renderer's current source.
unsafe fn loan(source: *const Source, owner: Raw) -> Option<*mut Recorded> {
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
    Some(record)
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
unsafe fn copy(app: &'static App, record: *const Recorded, out: Raw) -> bool {
    let record = &*record;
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
    again
        .lend((*record).memo.published(record.cast()), visit, context, out)
        .is_ok()
}

#[inline(never)]
unsafe fn again(app: &'static App, record: *mut Recorded) -> Result<Again, Refusal> {
    let list = &*(*record).source.owner.cast::<PaintedList>();
    let commands = slice::from_raw_parts((*record).commands, (*record).count.into());
    let labels = Labels::new(list, false, (*record).memo.sample);
    let memo = &(*record).memo;
    layered::reproduce(
        app,
        &painted(commands),
        &labels.recorder(),
        labels.style(),
        &memo.receipt,
        memo.signature,
    )
}

/// The native probe exercises this same check before any pointer cast or write.
#[cfg(all(crust_shipping, target_pointer_width = "64"))]
#[no_mangle]
pub extern "C" fn crust_sim_settings_slot() {
    const _: () = assert!(!crate::fits::<Recorded, [Command; SLOTS]>());
    crate::require_slot::<Recorded, [Command; SLOTS]>("Settings.recorded");
}
