//! Rust owner of a published dictionary page: word selection, lookup notice, definition,
//! plugin description and footnotes.
//!
//! The record lives in idle command slots of the screen that drew the page. Its address is the
//! identity of the presentation. The screen forgets it before it draws again or closes. All
//! calls run under the render lock.
use super::publication_physical::{self as physical, BandGeometry, Labels, Text};
use crate::{
    app::scene::list::{xp_native_splash_adopt, Operations, Replay, Rows, Use},
    display_source::DisplaySource,
};
use core::{
    ffi::c_void,
    mem::{size_of, ManuallyDrop, MaybeUninit},
    ptr::{self, NonNull},
};

type Raw = *mut c_void;
const ROWS: usize = 80;

/// Values of the committed screen that a later capture must show again.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Sample {
    pub message: Text,
    pub percent: u16,
    pub charging: bool,
    pub clock: [u8; 10],
}

/// Return the rows of the screen, or null. The page bytes stay valid until the first
/// preparation ends.
pub type Capture = unsafe extern "C" fn(*const c_void, &Sample, bool, &mut Text) -> Raw;

#[repr(C)]
pub struct Publication {
    owner: *const c_void,
    capture: Capture,
    sample: Sample,
    /// Messages that the reader actions drew over the lookup notice.
    pub(super) labels: Labels,
    pub(super) options: Raw,
    pub(super) selection: i32,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Publication>() == 52 && align_of::<Publication>() == 4);

/// One owner of detached rows and its operations.
pub struct Loan {
    owner: Raw,
    operations: &'static Operations,
}
impl Loan {
    /// # Safety
    /// The caller gives up `owner`, which must belong to `operations`.
    pub(in crate::app::epub) unsafe fn new(owner: Raw, operations: &'static Operations) -> Self {
        Self { owner, operations }
    }
    pub(super) fn into_parts(self) -> (Raw, &'static Operations) {
        let loan = ManuallyDrop::new(self);
        (loan.owner, loan.operations)
    }
    /// A refusal ends the rows: their owner must then be dropped.
    pub(in crate::app::epub) unsafe fn prepare(&self) -> bool {
        self.operations.prepare.is_none_or(|f| f(self.owner))
    }
    pub(in crate::app::epub) unsafe fn release_pixels(&self) {
        if let Some(f) = self.operations.release_pixels {
            f(self.owner);
        }
    }
    pub(in crate::app::epub) unsafe fn plan_bytes(&self) -> usize {
        self.operations.bytes.map_or(0, |f| f(self.owner))
    }
    pub(in crate::app::epub) unsafe fn copy(&self, out: *mut u8, first: i32, count: i32) -> bool {
        let band = (self.operations.band)(self.owner, first, count);
        if band.is_null() {
            return false;
        }
        if band != out.cast_const() {
            ptr::copy_nonoverlapping(band, out, count as usize * BandGeometry::current().stride);
        }
        true
    }
}
impl Drop for Loan {
    fn drop(&mut self) {
        unsafe { (self.operations.release)(self.owner) }
    }
}

static ONCE: Operations = Operations {
    band: xp_dictionary_page_band,
    release: xp_dictionary_page_release,
    prepare: None,
    release_pixels: None,
    scratch: None,
    bytes: None,
    all_prepared: false,
};
static REPEAT: Operations = Operations {
    prepare: Some(xp_dictionary_page_prepare),
    release_pixels: Some(xp_dictionary_page_release_pixels),
    ..ONCE
};
#[no_mangle]
unsafe extern "C" fn xp_dictionary_page_band(rows: Raw, first: i32, count: i32) -> *const u8 {
    physical::band(rows, first, count)
}
#[no_mangle]
unsafe extern "C" fn xp_dictionary_page_release(rows: Raw) {
    physical::release(rows)
}
#[no_mangle]
unsafe extern "C" fn xp_dictionary_page_prepare(rows: Raw) -> bool {
    physical::prepare(rows, None)
}
#[no_mangle]
unsafe extern "C" fn xp_dictionary_page_release_pixels(rows: Raw) {
    physical::release_pixels(rows)
}

/// Record a completed screen in its idle command slots and make it the displayed source.
/// Only the lookup notice accepts reader action messages.
///
/// # Safety
/// `storage` holds a `Publication` until the screen forgets it. `owner` lives as long.
pub(super) unsafe fn publish(
    storage: Raw,
    owner: *const c_void,
    capture: Capture,
    sample: Option<&Sample>,
    lookup: bool,
) {
    const EMPTY: Sample = Sample {
        message: Text {
            data: ptr::null(),
            len: 0,
        },
        percent: 0,
        charging: false,
        clock: [0; 10],
    };
    storage.cast::<Publication>().write(Publication {
        owner,
        capture,
        sample: *sample.unwrap_or(&EMPTY),
        labels: Labels {
            messages: [ptr::null(); 2],
            progress: [u8::MAX; 2],
        },
        options: ptr::null_mut(),
        selection: 0,
    });
    let replay = if lookup {
        xp_dictionary_lookup_replay
    } else {
        xp_dictionary_replay
    };
    physical::publish(storage, replay);
}

/// Capture the screen once and put the open dialog over it. This is the only place that wraps.
/// Kept out of its callers: their visitor and display frames must not lie under the recording.
#[inline(never)]
unsafe fn rows(page: *const Publication, repeat: bool) -> Option<Loan> {
    let page = &*page;
    let mut first = Text {
        data: ptr::null(),
        len: 0,
    };
    let owner = NonNull::new((page.capture)(page.owner, &page.sample, repeat, &mut first))?;
    let loan = Loan::new(owner.as_ptr(), if repeat { &REPEAT } else { &ONCE });
    // The model and its packed page stay locked until the first preparation returns.
    if !physical::prepare(owner.as_ptr(), Some(&first)) {
        return None;
    }
    if page.options.is_null() {
        return Some(loan);
    }
    physical::wrap(loan, page.options, page.selection, repeat)
}

/// Replay without reader actions, also the page under them.
#[no_mangle]
unsafe extern "C" fn xp_dictionary_replay(
    raw: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    let Some(loan) = rows(raw.cast(), repeat) else {
        return false;
    };
    if !out.is_null() {
        let (owner, operations) = loan.into_parts();
        xp_native_splash_adopt(out, owner, operations);
        return true;
    }
    let Some(visit) = visit else {
        return false;
    };
    let mut view = Rows {
        owner: ptr::from_ref(&loan).cast_mut().cast(),
        paint: xp_dictionary_paint,
        popup: None,
        scratch: ptr::null_mut(),
    };
    visit(context, &mut view);
    true
}
#[no_mangle]
unsafe extern "C" fn xp_dictionary_paint(raw: Raw, out: *mut u8, first: i32, count: i32) -> bool {
    (*raw.cast::<Loan>()).copy(out, first, count)
}

/// Replay of the lookup notice. The action owner lays its messages over the page.
#[no_mangle]
unsafe extern "C" fn xp_dictionary_lookup_replay(
    raw: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    unsafe fn remember(raw: Raw, labels: &Labels) -> bool {
        (*raw.cast::<Publication>()).labels = *labels;
        true
    }
    let labels = (*raw.cast::<Publication>()).labels;
    let root: (Raw, Replay) = (raw, xp_dictionary_lookup_replay);
    physical::actions(
        root,
        xp_dictionary_replay,
        &labels,
        remember,
        visit,
        context,
        out,
        repeat,
    )
}

/// Only the selector and the definition below it may supply the page of a dialog.
unsafe fn current(
    selection: *const c_void,
    definition: *const c_void,
) -> Option<NonNull<Publication>> {
    let source = physical::presentation().as_ref()?;
    let owner = source.owner.cast_const();
    if owner != selection && owner != definition {
        return None;
    }
    NonNull::new(source.owner.cast())
}

/// Draw `popup` over the page that is on the panel. A refusal keeps the previous dialog.
///
/// # Safety
/// `popup` stays valid until `forget_options` or until the page is forgotten.
pub(in crate::app::epub) unsafe fn submit(
    selection: *const c_void,
    definition: *const c_void,
    popup: Raw,
    selected: i32,
) -> bool {
    let Some(page) = current(selection, definition) else {
        return false;
    };
    // An overlay over the page has its own pixels, so its page cannot be the base.
    let displayed = physical::displayed();
    if displayed != physical::presentation() {
        return false;
    }
    let replay = (*displayed).replay;
    let page = page.as_ptr();
    let prior = ((*page).options, (*page).selection);
    (*page).options = popup;
    (*page).selection = selected;
    // Reader actions own the page after their first message.
    if (*page).labels.messages[0].is_null() {
        if let Some(loan) = rows(page, false) {
            if present(&loan, popup, page.cast(), replay) {
                return true;
            }
        }
    }
    ((*page).options, (*page).selection) = prior;
    false
}

pub(in crate::app::epub) unsafe fn forget_options(definition: *const c_void, popup: Raw) {
    if let Some(page) = current(ptr::null(), definition) {
        if (*page.as_ptr()).options == popup {
            physical::forget(page.as_ptr().cast());
        }
    }
}

struct Frame<'a> {
    rows: &'a Loan,
    strip: Strip,
    first_band: bool,
    inverted: bool,
}

/// One band in the default heap.
struct Strip(NonNull<u8>);
impl Drop for Strip {
    fn drop(&mut self) {
        unsafe { physical::free(self.0.as_ptr()) }
    }
}

impl<'a> Frame<'a> {
    /// The first band is painted before the display accepts the source.
    unsafe fn new(rows: &'a Loan) -> Option<Self> {
        let target = physical::target();
        let g = BandGeometry::current();
        if target.width != g.width as i32
            || target.height != g.height as i32
            || target.stride != g.stride as i32
            || target.buffer_len as usize != g.stride * g.height
            || target.strip != 0
            || target.scanning != 0
            || target.plane != 0
        {
            return None;
        }
        let strip = Strip(NonNull::new(physical::allocate(g.stride * ROWS))?);
        rows.copy(strip.0.as_ptr(), g.first() as i32, g.first_rows() as i32)
            .then_some(Self {
                rows,
                strip,
                first_band: true,
                inverted: physical::inverted(),
            })
    }
}

#[inline(never)]
unsafe fn present(loan: &Loan, popup: Raw, page: Raw, replay: Replay) -> bool {
    let Some(mut frame) = Frame::new(loan) else {
        return false;
    };
    let g = BandGeometry::current();
    let mut source = MaybeUninit::uninit();
    let source = source.write(DisplaySource {
        struct_size: size_of::<DisplaySource>() as u32,
        ctx: ptr::null_mut(),
        scratch: frame.strip.0.as_ptr(),
        capacity: (g.stride * ROWS) as u32,
        rows: ROWS as u16,
        width: g.width as u16,
        paint: Some(xp_dictionary_feed),
    });
    source.ctx = ptr::from_mut(&mut frame).cast();
    if !physical::source(source) {
        return false;
    }
    // Touch input may use the dialog as soon as its pixels are certain.
    physical::publish_geometry(popup);
    physical::refresh();
    // The update forgot the displayed source.
    physical::publish(page, replay);
    physical::source(ptr::null_mut());
    true
}

#[no_mangle]
unsafe extern "C" fn xp_dictionary_feed(raw: Raw, out: *mut u8, first: u16, rows: u16) -> u32 {
    const OK: u32 = 0;
    const INVALID: u32 = 1;
    let frame = &mut *raw.cast::<Frame>();
    let g = BandGeometry::current();
    let (at, count) = (usize::from(first), usize::from(rows));
    let ready = out == frame.strip.0.as_ptr()
        && (1..=ROWS).contains(&count)
        && at + count <= g.height
        && if frame.first_band {
            at == g.first() && count == g.first_rows()
        } else {
            frame.rows.copy(out, first.into(), rows.into())
        };
    if !ready {
        physical::abandon();
        return INVALID;
    }
    frame.first_band = false;
    if frame.inverted {
        for byte in core::slice::from_raw_parts_mut(out, count * g.stride) {
            *byte = !*byte;
        }
    }
    OK
}
