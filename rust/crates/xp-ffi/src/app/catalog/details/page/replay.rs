//! The Details page as a recorded list. The render lock pins the commands, the labels and
//! the page bytes until `forget`. The cover is decoded and the page font is loaded before
//! a recording starts. Only a repeatable copy keeps the file of a temporary cover alive
//! after the page is gone.
use super::*;
use crate::{
    app::{
        epub::{children::list::HeaderSample, details::xp_details_paint},
        presentation_source::Source,
        preview_page::xp_ui_plan_page_source,
        scene::{
            list::{
                self,
                layered::{Again, Window},
                leaves::{self, Custom, Header, Leaf},
                sleep_copy::{self, First},
                Use,
            },
            shown_list::{self, Describe, ShownList, Update},
        },
    },
    font_registry,
    ui_plan::{xp_ui_plan_image, xp_ui_plan_ready, Image, Plan},
};
use xp_core::{glyph::Clip, i18n::ids::STR_BACK};

type Raw = *mut c_void;

const HEADER: u32 = 1000;
const FOOTER: u32 = 1001;
const COVER: u32 = 1002;
pub(super) const HTML: u32 = 1003;

/// The decoded cover in the coordinates of the panel.
#[repr(C)]
struct Pixels {
    bits: *mut u8,
    rect: Rect,
}
impl Drop for Pixels {
    fn drop(&mut self) {
        unsafe { xp_native_details_cover_free(self.bits) }
    }
}

extern "C" {
    /// The path of the cover, which can be empty, and the bytes of the first page.
    fn xp_native_details_operands(surface: Raw, cover: *mut *const u8, page: *mut abi::Text);
    fn xp_native_details_cover(path: *const u8, rect: &Rect, out: *mut Pixels) -> bool;
    fn xp_native_details_cover_free(bits: *mut u8);
    fn xp_native_details_placeholder(rect: &Rect);
    /// Keep the file of a temporary cover for a copy. Another cover needs no loan.
    fn xp_native_details_lend(surface: Raw, loan: *mut Raw) -> bool;
    fn xp_native_details_unlend(loan: Raw);
}

/// Title, header, author and the other labels in the order of `Labels::offsets`. All
/// texts end with a NUL.
#[derive(Clone, Copy)]
pub(super) struct Operands {
    labels: [*const u8; 12],
    cover: *const u8,
    page: abi::Text,
}
impl Operands {
    pub(super) unsafe fn new(surface: Raw, labels: [*const u8; 12]) -> Self {
        let mut cover = ptr::null();
        let mut page = abi::Text::from_bytes(b"");
        xp_native_details_operands(surface, &mut cover, &mut page);
        Self {
            labels,
            cover,
            page,
        }
    }
    pub(super) fn has_page(&self) -> bool {
        self.page.len != 0
    }
    unsafe fn has_cover(&self) -> bool {
        *self.cover != 0
    }
}

/// The operands of one recording, with what had to be ready before it.
struct Leaves<'a> {
    operands: &'a Operands,
    pixels: Option<Pixels>,
    fonts: ScreenFonts,
    /// The first picture of a page can still wait for its HTML.
    live: bool,
}
/// The screen fonts of the page. The scan ends with the picture that needs them.
struct ScreenFonts(*const font_registry::Owner);
impl Drop for ScreenFonts {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { crate::font_runtime::end(self.0) }
        }
    }
}
impl<'a> Leaves<'a> {
    #[inline(never)]
    unsafe fn new(operands: &'a Operands, commands: &[Command]) -> Option<Self> {
        let rect = |resource| commands.iter().find(|c| c.resource == resource);
        let mut leaves = Self {
            operands,
            pixels: None,
            live: false,
            fonts: ScreenFonts(ptr::null()),
        };
        if let Some(c) = rect(COVER).filter(|_| operands.has_cover()) {
            let mut pixels = MaybeUninit::uninit();
            if !xp_native_details_cover(operands.cover, &c.rect, pixels.as_mut_ptr()) {
                return None;
            }
            leaves.pixels = Some(pixels.assume_init());
        }
        if let Some(c) = rect(HTML).filter(|_| operands.has_page()) {
            let page = operands.page;
            if !xp_details_paint(page.data, page.len, c.rect, c.font, &mut leaves.fonts.0) {
                return None;
            }
        }
        Some(leaves)
    }
}
impl Describe for Leaves<'_> {
    unsafe fn leaf(&mut self, c: &Command) -> Option<Leaf> {
        let own = self.operands;
        let label = |i: usize| abi::Text::from_bytes(bytes(own.labels[i]));
        let empty = abi::Text::from_bytes(b"");
        let custom = |draw, text| {
            Leaf::Custom(Custom {
                draw,
                text,
                words: [0; 2],
            })
        };
        Some(match c.resource {
            HEADER => Leaf::Header(Header::titled(own.labels[1])),
            FOOTER => {
                let app = crate::app::app()?;
                Leaf::Footer {
                    labels: [
                        app.resources.translate(STR_BACK),
                        label(10),
                        empty,
                        if *own.labels[9] == 0 {
                            empty
                        } else {
                            app.resources.translate(STR_DETAILS)
                        },
                    ],
                    mapped: false,
                }
            }
            COVER => match &self.pixels {
                Some(pixels) => custom(
                    cover,
                    abi::Text {
                        data: ptr::from_ref(pixels).cast(),
                        len: 0,
                    },
                ),
                None => custom(placeholder, empty),
            },
            HTML if !own.has_page() => return self.live.then_some(Leaf::Nothing),
            HTML => custom(page, own.page),
            h @ 1..=2 => Leaf::label(own.labels[h as usize - 1])?,
            h @ 16..=25 => Leaf::label(own.labels[h as usize - 14])?,
            _ => return None,
        })
    }
}
unsafe fn bytes<'a>(text: *const u8) -> &'a [u8] {
    core::ffi::CStr::from_ptr(text.cast()).to_bytes()
}

/// The plan copies the pixels.
unsafe extern "C" fn cover(own: *const c_void, plan: Raw, _: &Command, _: Rect) -> bool {
    const LANDSCAPE: u8 = 3;
    let pixels = &*(*own.cast::<Custom>()).text.data.cast::<Pixels>();
    let plan = &mut *plan.cast::<Plan>();
    let image = Image {
        bits: pixels.bits,
        rect: pixels.rect,
        width: pixels.rect.w as u16,
        height: pixels.rect.h as u16,
        mode: 0,
        rotation: 0,
        flags: 1,
    };
    let panel = list::target().glyphs;
    let clip = Clip {
        left: 0,
        top: 0,
        right: panel.width,
        bottom: panel.height,
    };
    xp_ui_plan_image(plan, &image, clip, LANDSCAPE, false);
    xp_ui_plan_ready(plan)
}
unsafe extern "C" fn placeholder(_: *const c_void, plan: Raw, c: &Command, clip: Rect) -> bool {
    let plan = plan.cast::<Plan>();
    leaves::scoped(plan, Some(&clip), || xp_native_details_placeholder(&c.rect));
    xp_ui_plan_ready(&*plan)
}
unsafe extern "C" fn page(own: *const c_void, plan: Raw, c: &Command, clip: Rect) -> bool {
    let page = (*own.cast::<Custom>()).text;
    let (x, y) = (i32::from(clip.x), i32::from(clip.y));
    let area = Clip {
        left: x,
        top: y,
        right: x + i32::from(clip.w),
        bottom: y + i32::from(clip.h),
    };
    xp_ui_plan_page_source(
        &mut *plan.cast(),
        page.data,
        page.len,
        c.font,
        c.rect.x.into(),
        c.rect.y.into(),
        clip,
        area,
        list::target().glyphs.orientation,
    )
}

/// The picture that the panel shows. Its address is the source of the screen.
#[repr(C)]
pub(super) struct Record {
    shown: ShownList,
    surface: Raw,
    commands: *const Command,
    operands: Operands,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::offset_of!(Record, shown) == 0);

/// A page on the loan of the panel.
pub(super) struct Shown<'a> {
    list: Update,
    _leaves: Leaves<'a>,
}

/// Record the page and lend it to the panel. The caller refreshes, then calls `finish`.
#[inline(never)]
pub(super) unsafe fn show<'a>(
    app: &'static App,
    operands: &'a Operands,
    commands: &[Command],
) -> Option<Shown<'a>> {
    let mut leaves = Leaves::new(operands, commands)?;
    leaves.live = true;
    let list = shown_list::install(app, commands, &mut leaves, None, Window::None)?;
    // The plan owns the pixels of the cover now.
    leaves.pixels = None;
    Some(Shown {
        list,
        _leaves: leaves,
    })
}
impl Shown<'_> {
    pub(super) unsafe fn finish(
        self,
        record: *mut Record,
        surface: Raw,
        operands: Operands,
        commands: *const Command,
    ) {
        (&raw mut (*record).surface).write(surface);
        (&raw mut (*record).commands).write(commands);
        (&raw mut (*record).operands).write(operands);
        let source = Source {
            owner: record.cast(),
            replay: xp_details_replay,
        };
        self.list
            .finish(&raw mut (*record).shown, source, "Details");
    }
}
pub(super) unsafe fn forget(record: *mut Record) {
    crate::app::scene::forget_record(record.cast_const().cast());
}

#[no_mangle]
unsafe extern "C" fn xp_details_replay(
    slot: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    let (Some(app), Some(shown)) = (crate::app::app(), shown_list::current(slot, visit, out))
    else {
        return false;
    };
    let record = slot.cast::<Record>();
    let count = shown.commands();
    if !(1..=COMMANDS).contains(&count) {
        return false;
    }
    let commands = core::slice::from_raw_parts((*record).commands, count.into());
    let operands = (*record).operands;
    if repeat && !out.is_null() {
        let memo = shown.memo();
        return sleep_copy::capture(
            app,
            &COPY,
            &memo.receipt,
            ptr::null_mut(),
            First::Now,
            out,
            || Kept::new((*record).surface, &operands, commands, memo.sample),
        );
    }
    let Some(mut leaves) = Leaves::new(&operands, commands) else {
        return false;
    };
    shown_list::again(app, commands, &mut leaves, shown)
        .is_some_and(|again| shown_list::lend(again, shown, visit, context, out))
}

static COPY: sleep_copy::Screen = sleep_copy::Screen {
    record: xp_details_record,
    destroy: xp_details_destroy,
};

/// Everything that sleep needs to decode and record the page again.
struct Kept {
    operands: Operands,
    commands: Vec<Command>,
    sample: Option<HeaderSample>,
    _texts: Vec<u8>,
    _cover: Loan,
}
/// The file of a temporary cover, or null.
struct Loan(Raw);
impl Drop for Loan {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { xp_native_details_unlend(self.0) }
        }
    }
}
impl Kept {
    #[inline(never)]
    unsafe fn new(
        surface: Raw,
        operands: &Operands,
        commands: &[Command],
        sample: Option<HeaderSample>,
    ) -> Option<Self> {
        let mut cover = Loan(ptr::null_mut());
        if !xp_native_details_lend(surface, &mut cover.0) {
            return None;
        }
        let mut copied = Vec::new();
        copied.try_reserve_exact(commands.len()).ok()?;
        copied.extend_from_slice(commands);
        let mut own = *operands;
        let mut texts: Vec<u8> = Vec::new();
        let length = |text| bytes(text).len() + 1;
        let size = own.labels.iter().map(|&text| length(text)).sum::<usize>()
            + length(own.cover)
            + own.page.len;
        texts.try_reserve_exact(size).ok()?;
        // The block never grows, so these addresses stay.
        let mut keep = |data: *const u8, length: usize| {
            let start = texts.as_ptr().add(texts.len());
            texts.extend_from_slice(core::slice::from_raw_parts(data, length));
            start
        };
        for text in own.labels.iter_mut().chain([&mut own.cover]) {
            *text = keep(*text, length(*text));
        }
        own.page.data = keep(own.page.data, own.page.len);
        Some(Self {
            operands: own,
            commands: copied,
            sample,
            _texts: texts,
            _cover: cover,
        })
    }
}

#[no_mangle]
unsafe extern "C" fn xp_details_record(raw: *const c_void, out: Raw) {
    let (copy, own) = sleep_copy::value::<Kept>(raw);
    let Some(mut leaves) = Leaves::new(&own.operands, &own.commands) else {
        return;
    };
    *out.cast::<Option<Again>>() =
        shown_list::reproduce(copy, &own.commands, &mut leaves, own.sample);
}
#[no_mangle]
unsafe extern "C" fn xp_details_destroy(raw: Raw) {
    sleep_copy::destroy::<Kept>(raw);
}
