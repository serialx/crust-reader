#![allow(unsafe_code)]
//! The displayed list of a reader child, the end page, Files or Library. All of them
//! share the leaves, the record of the shown picture and its replay. The record overlays
//! storage of its owner until that owner forgets the source. The caller of every function
//! here holds the render lock, which pins the owner, its commands and its labels.
use super::list::HeaderSample;
#[cfg(not(feature = "simple-band-compare"))]
use super::{
    menu_underlay::{reader_label, replay_percent, RowLabels},
    owned::Percent,
};
#[cfg(not(feature = "simple-band-compare"))]
use crate::app::{epub::EpubSession, row_presenter::chapter_cuts::Cuts as Lengths};
use crate::{
    app::{
        abi,
        epub::{book_owner::log, option_popup::current_source},
        files::device as files,
        icons,
        library_list::session as library,
        presentation_source::Source,
        row_presenter::Cuts,
        scene::list::{
            layered::{self, Again, Installed, Published, Style, Underlay, Window},
            layers::{Receipt, Refusal},
            leaves::{self, Custom, Header, Leaf},
            record,
            sleep_copy::{self, First},
            target, xp_native_source_publish, Use,
        },
    },
    font_registry::Owner as Fonts,
    font_runtime::screen::xp_font_screen_page_pixels,
    ui_plan::{Plan, Recorder},
};
use core::{
    ffi::{c_void, CStr},
    mem::{size_of, ManuallyDrop},
    ptr, slice,
};
use xp_core::i18n::ids::*;
use xp_ui::{
    home::{file_view, library_view},
    network::wifi_resources::SmallZ,
    reader_chrome::list::{self, Screen},
    scene::{Command, Kind, Rect, Refresh, Scene},
    utility,
};

type Raw = *mut c_void;

/// Kinds outside the reader `Screen` range.
pub(in crate::app) const LIBRARY: u8 = 0xfe;
pub(in crate::app) const FILES: u8 = 0xff;
/// The handles of the percent dialog above its menu.
pub(super) const INTERVAL: u32 = 0x4000_0000;
/// The first of the four footer labels of Files and Library, in the order of the buttons.
const BUTTONS: u32 = 0x8000_0120;
const TRASH: u32 = 0x8000_0008;
/// UI_10_FONT_ID in BuiltinFontIds.h, compared by test/replay_ownership/p15.
const BODY_FONT: i32 = 1322569422;

/// A text that ends with a NUL, or null. It lives until the next call or longer.
pub(in crate::app) type Text = unsafe extern "C" fn(Raw, u32) -> *const u8;

/// Every pointer outlives the source. Each owner forgets it before a repaint or drop.
#[derive(Clone, Copy)]
pub(in crate::app) enum Rows {
    #[cfg(not(feature = "simple-band-compare"))]
    List(*const Command, RowLabels),
    /// The combined commands expire with each update. Rebuild both layers.
    #[cfg(not(feature = "simple-band-compare"))]
    Percent(*const Percent, *const EpubSession),
    Files(*const Command, *const files::Display),
    /// The header painter needs mutable scratch for exactly one row loan.
    Library(
        *const Command,
        *const library::Window,
        *mut library::HeaderHits,
    ),
}

#[repr(C)]
pub(in crate::app) struct Record {
    source: Source,
    receipt: Receipt,
    /// The battery and the clock in the header of the picture.
    status: Option<HeaderSample>,
    kind: u8,
    /// No bookmarks, or for Files a folder header that is too long to record.
    flag: bool,
    /// Every list command, or only the overlay's for percent.
    count: u16,
    rows: Rows,
}
crate::app::scene::shown_list::starts_with_source!(Record: source);
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(size_of::<Record>() <= size_of::<[u32; 18]>());
    assert!(size_of::<Record>() <= size_of::<list::Theme>());
    assert!(size_of::<Record>() <= size_of::<utility::Layout>());
};

/// What the leaves of one list read.
pub(in crate::app) struct Labels {
    pub(in crate::app) kind: u8,
    pub(in crate::app) flag: bool,
    /// The percent dialog lies above a menu.
    pub(in crate::app) overlay: bool,
    pub(in crate::app) text: Text,
    pub(in crate::app) owner: Raw,
    /// Library only.
    pub(in crate::app) header: *mut library::HeaderHits,
}

/// Saved cuts for the first picture of an update. A replay uses the ordinary layout.
enum Lines<'a> {
    None,
    Rows(&'a Cuts),
    #[cfg(not(feature = "simple-band-compare"))]
    Titles(&'a mut Lengths),
}

/// The operands of one recording.
struct Recording<'a> {
    labels: &'a Labels,
    lines: Lines<'a>,
    fonts: *const Fonts,
    sample: Option<HeaderSample>,
    /// The first picture publishes the controls of the Library header.
    first: bool,
}

impl Labels {
    unsafe fn label(&self, handle: u32) -> *const u8 {
        (self.text)(self.owner, handle)
    }
    unsafe fn buttons(&self) -> Leaf {
        Leaf::Footer {
            labels: [0, 1, 2, 3].map(|i| {
                let text = self.label(BUTTONS + i);
                abi::Text::from_bytes(if text.is_null() {
                    &[]
                } else {
                    CStr::from_ptr(text.cast()).to_bytes()
                })
            }),
            mapped: true,
        }
    }

    /// The leaf of a command, without the header of Library. None refuses the picture.
    #[inline(never)]
    unsafe fn leaf(&self, c: &Command) -> Option<Leaf> {
        match self.kind {
            LIBRARY => self.library(c),
            FILES => self.files(c),
            kind => self.reader(kind, c),
        }
    }

    unsafe fn library(&self, c: &Command) -> Option<Leaf> {
        use library_view::{FOOTER, HELP};
        // The direction marks of home::tabs.
        const UP: u32 = 0x8000_0203;
        const DOWN: u32 = 0x8000_0204;
        if c.resource == FOOTER {
            return Some(self.buttons());
        }
        if c.kind == Kind::Bitmap as u8 {
            return self.file_icon(c.resource, 32);
        }
        match c.resource {
            UP | DOWN => Some(Leaf::Custom(Custom {
                draw: xp_library_mark_leaf,
                text: abi::Text::from_bytes(&[]),
                words: [u32::from(c.resource == DOWN), 0],
            })),
            h if h > HELP && h <= HELP + 4 => Some(help(self.label(h))),
            h => Leaf::label(self.label(h)),
        }
    }

    unsafe fn files(&self, c: &Command) -> Option<Leaf> {
        use file_view::{FOOTER, HEADER_FOLDER, HEADER_PICKER, HEADER_ROOT};
        match c.resource {
            HEADER_FOLDER if self.flag => Some(Leaf::Nothing),
            h @ (HEADER_FOLDER | HEADER_ROOT | HEADER_PICKER) => {
                let title = self.label(h);
                (!title.is_null()).then(|| Leaf::Header(Header::titled(title)))
            }
            FOOTER => Some(self.buttons()),
            h if c.kind == Kind::Bitmap as u8 => self.file_icon(h, 24),
            h => Leaf::label(self.label(h)),
        }
    }

    /// The label of a file icon is its number, or the file name in Files.
    unsafe fn file_icon(&self, handle: u32, size: u16) -> Option<Leaf> {
        if handle == TRASH {
            return Some(icon(icons::list(icons::TRASH)));
        }
        let label = self.label(handle);
        if label.is_null() {
            return None;
        }
        let id = if self.kind == FILES {
            crate::app::file_icon(CStr::from_ptr(label.cast()).to_bytes())
        } else {
            *label
        };
        let bits = library::browser_widget::numbered_icon(id, size);
        Some(icon((bits, size)))
    }

    unsafe fn reader(&self, kind: u8, c: &Command) -> Option<Leaf> {
        const DELETE: u32 = INTERVAL | utility::KEY_DELETE;
        const KEYPAD: u32 = INTERVAL | utility::KEY_FOOTER;
        const STEPS: u32 = INTERVAL | utility::FOOTER;
        match c.resource {
            list::HEADER => {
                let title = self.label(list::HEADER);
                return (!title.is_null()).then(|| {
                    Leaf::Header(Header {
                        theme_rect: kind == Screen::Menu as u8 || kind == Screen::Chapters as u8,
                        ..Header::titled(title)
                    })
                });
            }
            DELETE => return Some(icon(icons::list(icons::KEY_DELETE))),
            KEYPAD => {
                return Some(Leaf::Custom(Custom {
                    draw: xp_keypad_footer_leaf,
                    text: abi::Text::from_bytes(&[]),
                    words: [0; 2],
                }))
            }
            list::FOOTER | STEPS => return self.steps(kind, c.resource == STEPS),
            _ => {}
        }
        if c.kind == Kind::TextHandle as u8 {
            return Leaf::label(self.label(c.resource));
        }
        if c.resource == list::HELP {
            let label = self.label(list::HELP);
            return (!label.is_null()).then(|| help(label));
        }
        (c.kind == Kind::Bitmap as u8).then(|| {
            icon(icons::list(if c.resource == TRASH {
                icons::TRASH
            } else {
                icons::BOOKMARK
            }))
        })
    }

    unsafe fn steps(&self, kind: u8, interval: bool) -> Option<Leaf> {
        let services = crate::app::app()?.resources;
        let empty = kind == Screen::Bookmarks as u8 && self.flag;
        let confirm = if kind == Screen::End as u8 {
            STR_OPEN
        } else {
            STR_SELECT
        };
        let (up, down) = if interval {
            (
                abi::Text::from_terminated(b"-\0"),
                abi::Text::from_terminated(b"+\0"),
            )
        } else {
            (
                services.translate(STR_DIR_UP),
                services.translate(STR_DIR_DOWN),
            )
        };
        Some(Leaf::Footer {
            labels: [
                services.translate(STR_BACK),
                if empty {
                    abi::Text::from_terminated(b"\0")
                } else {
                    services.translate(confirm)
                },
                up,
                down,
            ],
            mapped: false,
        })
    }
}

fn icon((bits, size): (*const u8, u16)) -> Leaf {
    Leaf::Icon {
        bits,
        size,
        scene_clip: false,
    }
}
fn help(label: *const u8) -> Leaf {
    Leaf::Caption {
        label,
        trailing: ptr::null(),
        help: true,
    }
}

/// The keypad maps its four directions to the buttons, like the reader lists.
#[no_mangle]
pub(super) unsafe extern "C" fn xp_keypad_footer_leaf(
    _: *const c_void,
    plan: Raw,
    _: &Command,
    clip: Rect,
) -> bool {
    let Some(app) = crate::app::app() else {
        return false;
    };
    let labels = [
        app.resources.translate(STR_BACK),
        app.resources.translate(STR_SELECT),
        abi::Text::from_terminated(b"<\0"),
        abi::Text::from_terminated(b">\0"),
        abi::Text::from_terminated(b"^\0"),
        abi::Text::from_terminated(b"v\0"),
    ];
    leaves::scoped(plan.cast(), Some(&clip), || {
        crate::app::hints::paint(app.resources, &labels, None)
    });
    true
}

/// The arrow of the sorted column. The first word tells that it points down.
#[no_mangle]
unsafe extern "C" fn xp_library_mark_leaf(
    leaf: *const c_void,
    plan: Raw,
    c: &Command,
    clip: Rect,
) -> bool {
    use crate::ui_plan::{xp_ui_plan_triangle, Triangle};
    let down = (*leaf.cast::<Custom>()).words[0] != 0;
    let (x, y) = (c.rect.x, c.rect.y);
    let coordinates = if down {
        [x, y, x + 6, y, x + 3, y + 6]
    } else {
        [x + 3, y, x, y + 6, x + 6, y + 6]
    };
    let clip = xp_core::glyph::Clip {
        left: clip.x.into(),
        top: clip.y.into(),
        right: i32::from(clip.x) + i32::from(clip.w),
        bottom: i32::from(clip.y) + i32::from(clip.h),
    };
    xp_ui_plan_triangle(
        &mut *plan.cast::<Plan>(),
        Triangle { coordinates },
        clip,
        target().glyphs.orientation,
        u8::from(c.paint == 1),
    );
    true
}

/// The Library header of a sleep copy. Its text is the status and then the title.
#[no_mangle]
unsafe extern "C" fn xp_library_header_leaf(
    leaf: *const c_void,
    plan: Raw,
    c: &Command,
    clip: Rect,
) -> bool {
    let text = (*leaf.cast::<Custom>()).text.data;
    let status = text.cast::<HeaderSample>().read_unaligned();
    leaves::header(
        plan.cast(),
        c,
        clip,
        &Header::titled(text.add(size_of::<HeaderSample>())),
        &mut Some(status),
        leaves::Source::LibrarySleep,
    )
}

impl<'a> Recording<'a> {
    unsafe fn repeat(labels: &'a Labels, sample: Option<HeaderSample>) -> Self {
        Self {
            labels,
            lines: Lines::None,
            fonts: target().fonts,
            sample,
            first: false,
        }
    }
    fn recorder(&mut self) -> Recorder {
        Recorder {
            context: ptr::from_mut(self).cast(),
            valid: Some(valid),
            resource: Some(resource),
            preview: ptr::null_mut(),
        }
    }
    /// The saved lengths hold only while the font files supply the metrics.
    #[cfg(not(feature = "simple-band-compare"))]
    unsafe fn metrics(&self) -> bool {
        file_metrics(self.fonts)
    }

    #[inline(never)]
    unsafe fn library_header(&mut self, plan: *mut Plan, c: &Command, clip: Rect) -> bool {
        let title = self.labels.label(c.resource);
        let source = match self.labels.header.as_mut() {
            Some(hits) => leaves::Source::Library(hits, self.first),
            None => leaves::Source::LibrarySleep,
        };
        leaves::header(
            plan,
            c,
            clip,
            &Header::titled(title),
            &mut self.sample,
            source,
        ) && crate::ui_plan::xp_ui_plan_ready(&*plan)
    }

    /// Draw a row from its saved cuts. None leaves it to the ordinary layout.
    #[inline(never)]
    unsafe fn line(
        &mut self,
        plan: *mut Plan,
        c: &Command,
        clip: Rect,
        text: abi::Text,
    ) -> Option<bool> {
        let services = crate::app::app()?.resources;
        let bytes = text.bytes()?;
        let generation = record::generation(self.fonts);
        match &mut self.lines {
            Lines::None => None,
            Lines::Rows(cuts) => {
                let mut ready = true;
                let line = services.line_height(c.font) as i16;
                cuts.paint(c, generation, bytes, line, |run, part| {
                    ready = plain(plan, run, clip, part) && ready;
                })
                .then(|| ready)
            }
            #[cfg(not(feature = "simple-band-compare"))]
            Lines::Titles(cuts) => {
                let mut line = SmallZ::new();
                let fitted = cuts.fit(c, bytes, generation, &mut line, |z| {
                    services.text_width(abi::Text::from_bytes(z), c.font, c.style)
                });
                match fitted {
                    Ok(true) => Some(plain(plan, c, clip, line.as_bytes())),
                    Ok(false) => None,
                    // No memory for the line refuses the picture.
                    Err(_) => Some(false),
                }
            }
        }
    }
}

unsafe fn file_metrics(fonts: *const Fonts) -> bool {
    (*(*fonts).cache.get()).file_metrics()
}

/// One text line. A row holds its cuts on the stack, so this does not pass the other leaves.
#[inline(never)]
unsafe fn plain(plan: *mut Plan, c: &Command, clip: Rect, text: &[u8]) -> bool {
    leaves::scoped(plan, None, || {
        crate::app::text_paint::paint(c, clip, abi::Text::from_bytes(text))
    });
    crate::ui_plan::xp_ui_plan_ready(&*plan)
}

extern "C" fn valid(_: Raw, _: u32, generation: u32) -> bool {
    generation == 1
}
unsafe extern "C" fn resource(
    raw: Raw,
    plan: *mut Plan,
    c: &Command,
    clip: Rect,
    _: *const u8,
    _: usize,
) -> bool {
    let recording = &mut *raw.cast::<Recording<'_>>();
    if recording.labels.kind == LIBRARY && c.resource == library_view::HEADER {
        return recording.library_header(plan, c, clip);
    }
    let Some(leaf) = recording.labels.leaf(c) else {
        return false;
    };
    if let Leaf::Text(text) = leaf {
        #[cfg(not(feature = "simple-band-compare"))]
        if matches!(recording.lines, Lines::Titles(_)) && !recording.metrics() {
            recording.lines = Lines::None;
        }
        if !matches!(recording.lines, Lines::None) {
            if let Some(done) = recording.line(plan, c, clip, text) {
                return done;
            }
        }
    }
    leaves::draw(plan, c, clip, &leaf, &mut recording.sample)
}

fn scene(commands: &[Command]) -> Scene<'_> {
    Scene {
        commands,
        text: &[],
        interactions: &[],
        generation: 1,
        refresh: Refresh::None,
    }
}
fn style(labels: &Labels) -> Style {
    Style {
        underlay: if labels.kind == Screen::Bookmarks as u8 {
            Underlay::Bookmarks
        } else {
            Underlay::Standard
        },
        ..Style::PLAIN
    }
}

/// The menu measures the space between its words. The percent dialog has bold words too.
unsafe fn spaces(labels: &Labels) -> Option<record::Files> {
    if labels.kind != Screen::Menu as u8 {
        return None;
    }
    let files = record::space(BODY_FONT);
    let fonts = target().fonts;
    if labels.overlay && file_metrics(fonts) {
        xp_font_screen_page_pixels(fonts, BODY_FONT, c" ".as_ptr(), 3);
    }
    Some(files)
}

/// A list on the loan of the panel. The drop after the refresh ends the loan and makes a
/// complete picture the source of the screen.
pub(in crate::app) struct Live {
    installed: Option<Installed>,
    slot: *mut Record,
    status: Option<HeaderSample>,
    name: &'static str,
}

/// Record a list and lend it to the panel. The caller then calls `retain`, publishes its
/// hits and refreshes. `status` is the header of a menu that the panel shows already.
#[cfg(not(feature = "simple-band-compare"))]
#[inline(never)]
pub(in crate::app) unsafe fn prepare(
    slot: Slot,
    commands: &[Command],
    labels: &Labels,
    status: Option<HeaderSample>,
    titles: *mut Lengths,
) -> Option<Live> {
    let _files = spaces(labels);
    let mut recording = Recording {
        lines: match titles.as_mut() {
            Some(cuts) => Lines::Titles(cuts),
            None => Lines::None,
        },
        first: true,
        ..Recording::repeat(labels, status)
    };
    let window = if labels.kind == Screen::End as u8 {
        Window::None
    } else {
        Window::ReaderMenu
    };
    let mut shown = None;
    install(slot, commands, &mut recording, window, &mut shown);
    shown
}

/// `prepare` for Files and Library. They read the cuts saved in their own commands. The
/// working copy stays off the frame of the reader screens. The list goes directly to its
/// place in `shown`, because a copy would lie below the whole recording.
#[inline(never)]
pub(in crate::app) unsafe fn prepare_shelf(
    slot: Slot,
    commands: &[Command],
    labels: &Labels,
    shown: &mut Option<Live>,
) {
    let mut recording = Recording::repeat(labels, None);
    let cuts = Cuts::read(Some(record::generation(recording.fonts)), commands);
    recording.first = true;
    recording.lines = Lines::Rows(&cuts);
    install(slot, commands, &mut recording, Window::List, shown)
}

#[inline(always)]
unsafe fn install(
    slot: Slot,
    commands: &[Command],
    recording: &mut Recording<'_>,
    window: Window,
    shown: &mut Option<Live>,
) {
    #[cfg(all(crust_shipping, target_pointer_width = "64"))]
    let slot = slot.checked();
    *shown = None;
    let Some(app) = crate::app::app() else {
        return;
    };
    let recorder = recording.recorder();
    // `settle` moves the result out.
    let installed = ManuallyDrop::new(layered::prepare(
        app,
        &scene(commands),
        &recorder,
        style(recording.labels),
        window,
        ptr::null_mut(),
    ));
    settle(&installed, slot, recording, shown);
}

/// Keep the installed list. This runs after the recording has returned, so its copies do not
/// lie below that deep route. The caller gives `installed` away.
#[inline(never)]
unsafe fn settle(
    installed: &ManuallyDrop<Result<Installed, Refusal>>,
    slot: Raw,
    recording: &mut Recording<'_>,
    shown: &mut Option<Live>,
) {
    let Ok(installed) = ptr::from_ref(installed)
        .cast::<Result<Installed, Refusal>>()
        .read()
    else {
        return;
    };
    #[cfg(not(feature = "simple-band-compare"))]
    if let Lines::Titles(cuts) = &mut recording.lines {
        // Binding the glyphs moved the font table, but the lengths stay valid. A picture
        // without all its glyphs has no usable lengths.
        cuts.generation = if installed.partial() {
            0
        } else {
            record::generation(recording.fonts)
        };
    }
    *shown = Some(Live {
        installed: Some(installed),
        slot: slot.cast(),
        status: recording.sample,
        name: match recording.labels {
            Labels { overlay: true, .. } => "Menu percent",
            Labels { kind, .. } if *kind == Screen::End as u8 => "End of book",
            _ => "Reader list",
        },
    });
}

impl Live {
    /// The battery and the clock that the header shows.
    #[cfg(not(feature = "simple-band-compare"))]
    pub(super) fn status(&self) -> HeaderSample {
        self.status.unwrap_or_default()
    }

    /// Fill the record of this picture. Nobody reads it before the drop publishes it.
    #[inline(never)]
    pub(in crate::app) unsafe fn retain(&self, kind: u8, flag: bool, count: u16, rows: Rows) {
        self.slot.write(Record {
            source: Source {
                owner: self.slot.cast(),
                replay: xp_reader_list_replay,
            },
            receipt: Receipt::default(),
            status: self.status,
            kind,
            flag,
            count,
            rows,
        });
    }
}
impl Drop for Live {
    #[inline(never)]
    fn drop(&mut self) {
        let Some(installed) = self.installed.take() else {
            return;
        };
        unsafe {
            let shown = installed.finish();
            (*self.slot).receipt = shown.receipt;
            if shown.complete {
                xp_native_source_publish(self.slot.cast());
            }
            if let Some(app) = crate::app::app() {
                let text = format_args!("{} bands={}", self.name, shown.bands);
                log::with_tail(app.epub, 2, b"FBF", text, &[]);
            }
        }
    }
}

/// The picture of a record, for a screen that outlives the activity.
pub(super) unsafe fn picture(slot: *const c_void) -> (Receipt, Option<HeaderSample>) {
    let record = &*slot.cast::<Record>();
    (record.receipt, record.status)
}

/// Record a list again after its activity ended. The popups of the receipt are added
/// after this deep route has returned.
pub(in crate::app) struct Rebuild<'a> {
    pub(super) receipt: &'a Receipt,
    pub(super) status: Option<HeaderSample>,
    pub(super) again: Option<Again>,
}
impl Rebuild<'_> {
    /// False means that the list has changed or that memory is short.
    #[inline(never)]
    pub(in crate::app) unsafe fn record(&mut self, commands: &[Command], labels: &Labels) -> bool {
        let Some(app) = crate::app::app() else {
            return false;
        };
        let _files = spaces(labels);
        let mut recording = Recording::repeat(labels, self.status);
        let recorder = recording.recorder();
        self.again = layered::reproduce(
            app,
            &scene(commands),
            &recorder,
            style(labels),
            self.receipt,
            0,
        )
        .ok();
        self.again.is_some()
    }
}

unsafe extern "C" fn label(record: Raw, handle: u32) -> *const u8 {
    match (*record.cast::<Record>()).rows {
        Rows::Files(_, display) => files::replay_label(&*display, handle),
        Rows::Library(_, window, _) => library::replay_label(&*window, handle),
        #[cfg(not(feature = "simple-band-compare"))]
        Rows::List(_, labels) => reader_label(labels, handle),
        #[cfg(not(feature = "simple-band-compare"))]
        Rows::Percent(..) => ptr::null(),
    }
}

/// One synchronous visit or copy of a shown record.
pub(super) struct Delivery {
    record: *mut Record,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
}

#[no_mangle]
unsafe extern "C" fn xp_reader_list_replay(
    slot: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if slot.is_null() || visit.is_some() != out.is_null() {
        return false;
    }
    let mut request = Delivery {
        record: slot.cast(),
        visit,
        context,
        out,
        repeat: repeat && !out.is_null(),
    };
    match (*request.record).rows {
        #[cfg(not(feature = "simple-band-compare"))]
        Rows::Percent(owner, parent) => {
            let count = (*request.record).count;
            replay_percent(&*owner, &*parent, count, &mut request)
        }
        _ => list_rows(&mut request),
    }
}

// A separate frame keeps the menu rebuild off the plain list visit.
#[inline(never)]
unsafe fn list_rows(request: &mut Delivery) -> bool {
    let record = &*request.record;
    let (commands, header) = match record.rows {
        Rows::Files(commands, _) => (commands, ptr::null_mut()),
        Rows::Library(commands, _, header) => (commands, header),
        #[cfg(not(feature = "simple-band-compare"))]
        Rows::List(commands, _) => (commands, ptr::null_mut()),
        #[cfg(not(feature = "simple-band-compare"))]
        Rows::Percent(..) => return false,
    };
    let labels = Labels {
        kind: record.kind,
        flag: record.flag,
        overlay: false,
        text: label,
        owner: request.record.cast(),
        header,
    };
    let commands = slice::from_raw_parts(commands, record.count.into());
    request.deliver(commands, &labels)
}

impl Delivery {
    /// A refused repeatable copy falls back to one set of frozen rows.
    pub(super) unsafe fn deliver(&mut self, commands: &[Command], labels: &Labels) -> bool {
        (self.repeat && self.copy(commands, labels)) || self.visit(commands, labels)
    }

    /// Pointers and labels stay off the frame of `visit`, the deepest route of a list.
    #[inline(never)]
    unsafe fn copy(&self, commands: &[Command], labels: &Labels) -> bool {
        let record = &*self.record;
        let Some(app) = crate::app::app() else {
            return false;
        };
        if current_source() != self.record.cast() {
            return false;
        }
        // Commands::copy keeps a text before it asks for the next leaf.
        let mut title = SmallZ::new();
        sleep_copy::described(
            app,
            commands,
            &record.receipt,
            record.status,
            Underlay::Standard,
            match labels.kind {
                FILES | LIBRARY => First::Now,
                _ => First::Reader,
            },
            self.out,
            &mut |c| {
                if labels.kind == LIBRARY && c.resource == library_view::HEADER {
                    return library_title(labels, c, record.status?, &mut title);
                }
                labels.leaf(c)
            },
        )
    }

    #[inline(never)]
    unsafe fn visit(&mut self, commands: &[Command], labels: &Labels) -> bool {
        let Some(app) = crate::app::app() else {
            return false;
        };
        let _files = spaces(labels);
        let record = &mut *self.record;
        let mut recording = Recording::repeat(labels, record.status);
        let recorder = recording.recorder();
        let published = Published {
            source: ptr::from_ref(&record.source).cast(),
            receipt: &mut record.receipt,
            signature: 0,
            popups: true,
        };
        layered::replay(
            app,
            &scene(commands),
            &recorder,
            style(labels),
            published,
            self.visit,
            self.context,
            self.out,
        )
        .is_ok()
    }
}

/// The text of `xp_library_header_leaf`.
unsafe fn library_title(
    labels: &Labels,
    c: &Command,
    status: HeaderSample,
    text: &mut SmallZ,
) -> Option<Leaf> {
    let title = labels.label(c.resource);
    if title.is_null() {
        return None;
    }
    let status = slice::from_raw_parts(
        ptr::from_ref(&status).cast::<u8>(),
        size_of::<HeaderSample>(),
    );
    let title = CStr::from_ptr(title.cast()).to_bytes();
    text.try_reserve(status.len() + title.len()).ok()?;
    text.write_joined(&[status, title]).ok()?;
    Some(Leaf::Custom(Custom {
        draw: xp_library_header_leaf,
        text: abi::Text::from_bytes(text.as_bytes()),
        words: [0; 2],
    }))
}

// Erase the address only after taking the storage type from the owner.
// The render lock still pins the backing through publication and withdrawal.
#[cfg(not(all(crust_shipping, target_pointer_width = "64")))]
pub(in crate::app) type Slot = Raw;

#[cfg(not(all(crust_shipping, target_pointer_width = "64")))]
#[inline(always)]
pub(in crate::app) fn slot<T>(storage: *mut T) -> Slot {
    storage.cast()
}

#[cfg(all(crust_shipping, target_pointer_width = "64"))]
pub(in crate::app) struct Slot {
    address: Raw,
}

#[cfg(all(crust_shipping, target_pointer_width = "64"))]
pub(in crate::app) fn slot<T>(storage: *mut T) -> Slot {
    crate::require_slot::<Record, T>("epub.children.displayed");
    Slot {
        address: storage.cast(),
    }
}

#[cfg(all(crust_shipping, target_pointer_width = "64"))]
impl Slot {
    fn checked(self) -> Raw {
        assert!(!self.address.is_null() && self.address.cast::<Record>().is_aligned());
        self.address
    }
}
