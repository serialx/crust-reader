//! The update screens as a recorded list. The canvas keeps the record of the shown
//! picture, and its resource lock pins the commands and the texts through a delivery.
use super::*;
use crate::app::{
    presentation_source::{xp_native_sleep_displayed, Source},
    scene::{
        list::{
            layered::{Again, Window},
            leaves::{Header, Leaf},
            sleep_copy::First,
            Use,
        },
        shown_list::{self, Describe, ShownList},
    },
};
use xp_ui::scene::Command;

const HEADER: u32 = 0x8000_0001;
const FOOTER: u32 = 0x8000_0002;
/// The bar is in the scene already.
const PROGRESS: u32 = 0x8000_0003;
/// UI_10_FONT_ID in BuiltinFontIds.h, for the line below the bar.
const LINE_FONT: i32 = 1322569422;

/// The labels are in the order of the buttons.
type Footer = [*const c_char; 4];
#[repr(C)]
struct Record {
    shown: ShownList,
    footer: Footer,
}
// Match UpdateCanvas::completed.record on each pointer width.
#[cfg(target_pointer_width = "64")]
type RecordBank = [usize; 15];
#[cfg(target_pointer_width = "32")]
type RecordBank = [u32; 18];
const _: () = {
    assert!(mem::size_of::<Record>() <= mem::size_of::<RecordBank>());
    assert!(mem::align_of::<Record>() <= mem::align_of::<RecordBank>());
};
#[cfg(any(not(crust_shipping), target_pointer_width = "32"))]
const _: () = assert!(mem::size_of::<Record>() == 72 && mem::offset_of!(Record, shown) == 0);

#[repr(C)]
struct Chrome {
    title: *const c_char,
    subtitle: *const c_char,
    footer: Footer,
}

#[allow(improper_ctypes)] // C++ keeps the record as words.
extern "C" {
    fn xp_update_loan(canvas: Raw, bank: *mut Buffer, replay: bool) -> *mut Record;
    fn xp_update_progress(kind: u8, bar: *const Rect, line_height: i32) -> progress::Metrics;
}

struct Leaves {
    canvas: Raw,
    chrome: Chrome,
}
impl Leaves {
    unsafe fn new(canvas: Raw, kind: i32) -> Self {
        let data = &*canvas.cast::<Content>();
        let mut chrome = data
            .view
            .chrome(&data.catalogue, kind as u8, data.view.selected);
        crate::app::buttons::map_labels(&mut *chrome.as_mut_ptr().add(2).cast());
        Self {
            canvas,
            chrome: Chrome {
                title: chrome[0],
                subtitle: chrome[1],
                footer: [chrome[2], chrome[3], chrome[4], chrome[5]],
            },
        }
    }
}
impl Describe for Leaves {
    unsafe fn leaf(&mut self, command: &Command) -> Option<Leaf> {
        let chrome = &self.chrome;
        Some(match command.resource {
            HEADER => Leaf::Header(Header {
                trailing: chrome.subtitle.cast(),
                ..Header::titled(chrome.title.cast())
            }),
            FOOTER => Leaf::Footer {
                labels: chrome
                    .footer
                    .map(|label| abi::Text::from_bytes(CStr::from_ptr(label).to_bytes())),
                mapped: true,
            },
            PROGRESS => Leaf::Nothing,
            handle => Leaf::label((*self.canvas.cast::<Content>()).view.text(handle).cast())?,
        })
    }
}

// Match the 32-bit UI log even when a scene carries a signed font value.
// Progress commands store the percentage itself, with a fixed total of 100.
fn log_progress(commands: &[Command], mut write: impl FnMut(core::fmt::Arguments<'_>)) {
    for command in commands {
        if command.resource == PROGRESS {
            write(format_args!(
                "Drawing progress bar: current={}, total=100, percent={}",
                command.font as u32, command.font
            ));
        }
    }
}

/// A list on the loan of the panel. A refresh of `region` is enough if it is not empty.
pub(super) struct Update {
    list: shown_list::Update,
    record: *mut Record,
    footer: Footer,
    pub(super) region: Rect,
}

/// The digest of the shown list around its progress region. The next build ends the list.
pub(super) unsafe fn previous(canvas: Raw) -> u32 {
    let mut bank = MaybeUninit::uninit();
    #[cfg(all(crust_shipping, target_pointer_width = "64"))]
    crate::require_slot::<Record, RecordBank>("xp_update_loan");
    let record = xp_update_loan(canvas, bank.as_mut_ptr(), false);
    if xp_native_sleep_displayed().cast() != record.cast_const() {
        return 0;
    }
    (*record).shown.slot.receipt.outside()
}

#[inline(never)]
pub(super) unsafe fn install(canvas: Raw, scene: &SceneView, previous: u32) -> Option<Update> {
    let app = app()?;
    let commands = core::slice::from_raw_parts(scene.commands, scene.command_count.into());
    let kind = commands
        .iter()
        .find(|command| command.resource == FOOTER)
        .map_or(0, |command| command.font);
    let mut leaves = Leaves::new(canvas, kind);
    let mut list = shown_list::install(app, commands, &mut leaves, None, Window::None)?;
    let line = app.resources.line_height(LINE_FONT);
    log_progress(commands, |message| {
        crate::app::epub::book_owner::log::with_tail(app.epub, 0, b"UI", message, &[]);
    });
    let kind = (*canvas.cast::<Content>()).view.painting.kind;
    let mut region = if kind == CACHE {
        Rect::default()
    } else {
        xp_update_progress(kind, bar(commands), line).region()
    };
    if region.h != 0 && !list.progress(region, previous) {
        region.h = 0;
    }
    let mut bank = MaybeUninit::uninit();
    Some(Update {
        list,
        record: {
            #[cfg(all(crust_shipping, target_pointer_width = "64"))]
            crate::require_slot::<Record, RecordBank>("xp_update_loan");
            xp_update_loan(canvas, bank.as_mut_ptr(), false)
        },
        footer: leaves.chrome.footer,
        region,
    })
}

impl Update {
    /// Call this after the refresh. The input bank of the canvas stays before the record.
    pub(super) unsafe fn finish(self, canvas: Raw, name: &str) {
        (&raw mut (*self.record).footer).write(self.footer);
        let source = Source {
            owner: canvas,
            replay: xp_update_replay,
        };
        self.list
            .finish(&raw mut (*self.record).shown, source, name);
    }
}

#[no_mangle]
unsafe extern "C" fn xp_update_replay(
    canvas: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if canvas.is_null() {
        return false;
    }
    xp_update_lock(canvas);
    let _guard = Lock(canvas);
    let mut bank = MaybeUninit::<Buffer>::uninit();
    #[cfg(all(crust_shipping, target_pointer_width = "64"))]
    crate::require_slot::<Record, RecordBank>("xp_update_loan");
    let record = xp_update_loan(canvas, bank.as_mut_ptr(), true);
    if !record.is_null() && (*canvas.cast::<Content>()).view.painting.kind == FONTS {
        let c = canvas.cast::<Content>();
        (*c).view.lend(&(*c).catalogue);
    }
    let delivered = deliver(canvas, record, bank, visit, context, out, repeat);
    (*canvas.cast::<Content>()).view.status = Default::default();
    delivered
}

#[inline(always)]
unsafe fn deliver(
    canvas: Raw,
    record: *mut Record,
    bank: MaybeUninit<Buffer>,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    let (Some(app), Some(shown)) = (app(), shown_list::current(record.cast(), visit, out)) else {
        return false;
    };
    let bank = bank.assume_init();
    let count = shown.commands();
    if count == 0 || count > bank.command_capacity || bank.commands.is_null() {
        return false;
    }
    let commands = core::slice::from_raw_parts(bank.commands, count.into());
    let footer = &(*record).footer;
    if repeat && !out.is_null() {
        return keep(app, commands, canvas, footer, shown, out);
    }
    again(app, commands, canvas, footer, shown)
        .is_some_and(|again| shown_list::lend(again, shown, visit, context, out))
}

#[inline(never)]
unsafe fn keep(
    app: &'static App,
    commands: &[Command],
    canvas: Raw,
    footer: &Footer,
    shown: &ShownList,
    out: Raw,
) -> bool {
    let mut leaves = Leaves::new(canvas, 0);
    leaves.chrome.footer = *footer;
    shown_list::copy(app, commands, &mut leaves, shown, First::Now, out)
}

#[inline(never)]
unsafe fn again(
    app: &'static App,
    commands: &[Command],
    canvas: Raw,
    footer: &Footer,
    shown: &mut ShownList,
) -> Option<Again> {
    let mut leaves = Leaves::new(canvas, 0);
    leaves.chrome.footer = *footer;
    shown_list::again(app, commands, &mut leaves, shown)
}
