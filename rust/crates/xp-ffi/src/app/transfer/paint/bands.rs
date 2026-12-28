//! The Transfer screens as a recorded list. The render lock pins the commands and the
//! strings of the frame until `forget`. A replay reads no socket, input or server state.
use super::*;
use crate::{
    app::{
        catalog::shell::paint::{qr_leaf, qr_modules},
        presentation_source::Source,
        resources::Buffer,
        scene::{
            list::{
                layered::{Again, Window},
                leaves::{self, Custom, Header, Leaf},
                sleep_copy::First,
                Use,
            },
            shown_list::{self, Describe, ShownList},
        },
    },
    ui_plan::{xp_ui_plan_ready, Plan},
};
use xp_ui::scene::Rect;

#[repr(C)]
pub(super) struct Record {
    pub(super) shown: ShownList,
    labels: Labels,
    commands: *const Command,
    used: usize,
}
shown_list::starts_with_source!(Record: shown);

/// What the leaves of one recording read.
struct Operands<'a> {
    app: &'static App,
    labels: &'a Labels,
    /// A sleep copy takes the modules of a code, because its server may be gone later.
    modules: Option<Option<Buffer>>,
}
impl Describe for Operands<'_> {
    unsafe fn leaf(&mut self, c: &Command) -> Option<Leaf> {
        let l = self.labels;
        Some(match c.resource {
            HEADER => Leaf::Header(Header::titled(l.title.cast())),
            FOOTER => {
                let empty = abi::Text::from_bytes(b"");
                let exit = abi::Text::from_bytes(CStr::from_ptr(l.exit).to_bytes());
                Leaf::Footer {
                    labels: [exit, empty, empty, empty],
                    mapped: false,
                }
            }
            cv::SUBHEADER | wv::SUBHEADER => Leaf::Caption {
                label: l.ssid.cast(),
                trailing: l.address.cast(),
                help: false,
            },
            cv::PROGRESS if l.bar.label[0] == 0 => Leaf::Nothing,
            cv::PROGRESS => Leaf::Custom(Custom {
                draw: bar,
                text: text(l.bar.label.as_ptr().cast())?,
                words: [l.bar.fill.w as u32, l.bar.label_y as u32],
            }),
            handle => {
                let text = text(*l.text.get((handle % 100) as usize)?)?;
                match handle {
                    wv::WIFI_QR | wv::URL_QR => return self.code(text),
                    _ if l.calibre => Leaf::Text(text),
                    _ => Leaf::Custom(Custom {
                        draw: line,
                        text,
                        words: [0; 2],
                    }),
                }
            }
        })
    }
}
impl Operands<'_> {
    #[inline(never)]
    unsafe fn code(&mut self, mut text: abi::Text) -> Option<Leaf> {
        let mut size = 0;
        if let Some(kept) = &mut self.modules {
            let (bits, modules) = qr_modules(self.app.resources, text.bytes()?)?;
            text = abi::Text {
                data: bits.as_ptr(),
                len: bits.len(),
            };
            *kept = Some(bits);
            size = modules;
        }
        Some(qr_leaf(text, size))
    }
}
unsafe fn text(p: *const c_char) -> Option<abi::Text> {
    (!p.is_null()).then(|| abi::Text::from_bytes(CStr::from_ptr(p).to_bytes()))
}

unsafe extern "C" fn line(own: *const c_void, plan: *mut c_void, c: &Command, clip: Rect) -> bool {
    let own = &*own.cast::<Custom>();
    custom(plan, &clip, |r| draw_text(r, c, clip, own.text.data.cast()))
}
unsafe extern "C" fn bar(own: *const c_void, plan: *mut c_void, c: &Command, clip: Rect) -> bool {
    let own = &*own.cast::<Custom>();
    let [width, y] = own.words.map(|word| word as i16);
    let fill = Rect {
        x: c.rect.x + 2,
        y: c.rect.y + 2,
        w: width,
        h: c.rect.h - 4,
    };
    custom(plan, &clip, |r| {
        progress(r, c.rect, fill, y, own.text.data.cast(), clip)
    })
}
#[inline(always)]
unsafe fn custom(plan: *mut c_void, clip: &Rect, draw: impl FnOnce(&abi::Resources)) -> bool {
    let Some(app) = app() else { return false };
    let plan = plan.cast::<Plan>();
    leaves::scoped(plan, Some(clip), || draw(app.resources));
    xp_ui_plan_ready(&*plan)
}

/// Show the screen and publish it, if the panel took every row.
#[inline(never)]
pub(super) unsafe fn show(
    app: &'static App,
    slot: *mut MaybeUninit<Record>,
    capture: &Capture,
    commands: &[Command],
    refresh: Refresh,
) -> Option<()> {
    let slot = slot.cast::<Record>();
    let shown = ptr::addr_of_mut!((*slot).shown);
    let labels = &capture.labels;
    let mut leaves = Operands {
        app,
        labels,
        modules: None,
    };
    let window = Window::None;
    let mut list = shown_list::install(app, commands, &mut leaves, None, window)?;
    ptr::addr_of_mut!((*slot).labels).write(ptr::read(labels));
    (*slot).commands = commands.as_ptr();
    (*slot).used = commands.len();
    // The first running paint seeds the outside digest. Only X4 UC8279 can
    // accept a matching region. Keep the complete list for screenshots and sleep.
    let region = capture.status_top.map(|y| Rect {
        y,
        h: capture.layout.screen.h - y,
        ..capture.layout.screen
    });
    if let Some(rect) = region.filter(|&rect| list.progress(rect, capture.previous)) {
        crate::app::catalog::shell::update_window(rect)
    } else {
        (app.resources.refresh)(refresh as u8)
    }
    let name = if labels.calibre {
        "CalibreConnect"
    } else {
        "Web server"
    };
    let source = Source {
        owner: slot.cast(),
        replay: xp_transfer_replay,
    };
    list.finish(shown, source, name);
    Some(())
}

#[no_mangle]
unsafe extern "C" fn xp_transfer_replay(
    slot: *mut c_void,
    visit: Use,
    context: *mut c_void,
    out: *mut c_void,
    repeat: bool,
) -> bool {
    let (Some(app), Some(shown)) = (app(), shown_list::current(slot, visit, out)) else {
        return false;
    };
    // Replay can put a screenshot border, a popup or sleep over the picture.
    // Discard only the progress digest. A real popup has outside() == 0 and
    // still needs its receipt to replay the whole picture.
    let receipt = &mut shown.slot.receipt;
    if receipt.outside() != 0 {
        *receipt = receipt.without_popups();
    }
    let record = &*slot.cast::<Record>();
    if !out.is_null() && (repeat || shown_list::for_sleep(out)) {
        return keep(app, record, shown, out);
    }
    again(app, record, shown, !out.is_null())
        .is_some_and(|again| shown_list::lend(again, shown, visit, context, out))
}

/// Network teardown frees the radio heap before sleep first asks for pixels.
#[inline(never)]
unsafe fn keep(app: &'static App, record: &Record, shown: &ShownList, out: *mut c_void) -> bool {
    let mut leaves = operands(app, record, true);
    shown_list::copy(app, commands(record), &mut leaves, shown, First::Later, out)
}

#[inline(never)]
unsafe fn again(
    app: &'static App,
    record: &Record,
    shown: &mut ShownList,
    owned: bool,
) -> Option<Again> {
    let mut leaves = operands(app, record, owned);
    shown_list::again(app, commands(record), &mut leaves, shown)
}

unsafe fn commands(record: &Record) -> &[Command] {
    core::slice::from_raw_parts(record.commands, record.used)
}
unsafe fn operands<'a>(app: &'static App, record: &'a Record, owned: bool) -> Operands<'a> {
    Operands {
        app,
        labels: &record.labels,
        modules: owned.then_some(None),
    }
}
