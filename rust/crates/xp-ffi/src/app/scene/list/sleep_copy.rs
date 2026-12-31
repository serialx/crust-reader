//! A copy of a shown list that sleep can keep. It drops its pixels when memory is short
//! and records them again when sleep needs them.
//!
//! `capture` keeps the picture and one owner of the screen. The screen records the
//! picture again in its `record` function, with `layered::reproduce`. `Commands` does
//! this for a screen that is described by its commands and leaves. The caller holds the
//! render lock. After a refused copy it can still give one frozen picture away.
extern crate alloc;
use super::{
    layered::{self, xp_layered_band, xp_layered_bytes, xp_layered_release, xp_layered_scratch},
    layered::{Again, Below, Frozen, Style},
    layers::{Kept, Receipt, Refusal},
    leaves::{self, Leaf},
    target, xp_native_splash_adopt, Operations,
};
use crate::{
    app::{
        abi, epub::children::list::HeaderSample, epub::option_popup::layer as options,
        text_paint::XP_APP_TEXT_FACTS, App,
    },
    ui_plan::{Plan, Recorder},
};
use alloc::boxed::Box;
use core::{
    alloc::Layout,
    cell::Cell,
    ffi::c_void,
    mem::MaybeUninit,
    ptr::{self, NonNull},
    slice,
};
use xp_ui::scene::{Command, Kind, Rect, Refresh, Scene};

type Raw = *mut c_void;

/// DetachedRows, with its rows or empty.
#[repr(C)]
pub(super) struct Detached {
    flags: [bool; 2],
    pub(super) owner: Raw,
    pub(super) operations: *const Operations,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<Detached>() == 12);
impl Detached {
    /// Move the rows out of a live DetachedRows, if there is one. Its request flags stay.
    fn take(from: Option<&mut Self>) -> Self {
        let mut rows = Self {
            flags: [false; 2],
            owner: ptr::null_mut(),
            operations: ptr::null(),
        };
        if let Some(from) = from {
            core::mem::swap(&mut rows.owner, &mut from.owner);
            core::mem::swap(&mut rows.operations, &mut from.operations);
        }
        rows
    }
}
impl Drop for Detached {
    fn drop(&mut self) {
        if let Some(operations) = unsafe { self.operations.as_ref() } {
            unsafe { (operations.release)(self.owner) }
        }
    }
}

/// One static table per screen. Both functions are exports of the screen.
#[repr(C)]
pub(in crate::app) struct Screen {
    /// Get a `Copy` and an empty `Option<Again>`. Fill the option with
    /// `layered::reproduce`, or leave it empty. The recorded orientation is active.
    pub(in crate::app) record: unsafe extern "C" fn(*const c_void, Raw),
    /// The body is `destroy` with the type that `capture` got.
    pub(in crate::app) destroy: unsafe extern "C" fn(Raw),
}

/// The picture of the copy. The operands of the screen follow it.
#[repr(C)]
pub(in crate::app) struct Copy {
    screen: &'static Screen,
    app: &'static App,
    kept: Kept<options::Copy>,
    pixels: Option<NonNull<Frozen>>,
    below: Detached,
    orientation: u8,
    keep_for_artwork: bool,
}
#[repr(C)]
struct Stored<T> {
    copy: Copy,
    value: T,
}

impl Copy {
    /// Rows that the copy keeps below the list, for `Style::below`.
    pub(in crate::app) fn below(&self) -> Option<Below> {
        unsafe { Below::new(ptr::from_ref(&self.below).cast_mut().cast()) }
    }
    pub(in crate::app) fn app(&self) -> &'static App {
        self.app
    }
    pub(in crate::app) fn receipt(&self) -> &Receipt {
        &self.kept.receipt
    }

    fn pixels(&self) -> Raw {
        self.pixels.map_or(ptr::null_mut(), |p| p.as_ptr().cast())
    }

    fn drop_pixels(&mut self) {
        if let Some(pixels) = self.pixels.take() {
            unsafe { xp_layered_release(pixels.as_ptr().cast()) }
        }
    }

    unsafe fn record(&mut self) -> Result<(), Refusal> {
        if let Some(below) = self.below() {
            let (owner, operations) = below.rows();
            if let Some(prepare) = operations.prepare {
                if !prepare(owner) {
                    return Err(Refusal::Display);
                }
            }
        }
        let mut again: Option<Again> = None;
        (self.screen.record)(ptr::from_ref(self).cast(), ptr::from_mut(&mut again).cast());
        // A picture above other rows was never published with its popups.
        let publish = self.below.operations.is_null();
        let frozen = again
            .ok_or(Refusal::Changed)?
            .freeze(&self.kept.receipt, publish)?;
        self.pixels = Some(NonNull::from(Box::leak(frozen)));
        Ok(())
    }
}
impl Drop for Copy {
    fn drop(&mut self) {
        self.drop_pixels();
    }
}

/// When a copy records its picture for the first time.
#[derive(Clone, core::marker::Copy, PartialEq, Eq)]
pub(in crate::app) enum First {
    Now,
    /// Freeze now, before the reader releases the SD fonts on exit.
    Reader,
    /// The visible preview uses a book face from the card that reader exit releases.
    ReaderPreview,
    /// Sleep asks for the pixels later, when other memory is free again.
    Later,
}

/// Copy the picture of `receipt` into `out`, a DetachedRows. The caller checked that this
/// is the shown picture. `below` is a DetachedRows whose rows move into the copy, or null.
/// `value` copies the operands. A refusal leaves `out` as it was, but not `below`.
#[inline(always)]
pub(in crate::app) unsafe fn capture<T>(
    app: &'static App,
    screen: &'static Screen,
    receipt: &Receipt,
    below: Raw,
    first: First,
    out: Raw,
    value: impl FnOnce() -> Option<T>,
) -> bool {
    // The operands leave the stack before the popups are recorded.
    match store(app, screen, receipt, below, value) {
        Some(copy) => finish(copy.as_ptr(), first, out),
        None => false,
    }
}

#[inline(never)]
unsafe fn store<T>(
    app: &'static App,
    screen: &'static Screen,
    receipt: &Receipt,
    below: Raw,
    value: impl FnOnce() -> Option<T>,
) -> Option<NonNull<Copy>> {
    let slot = NonNull::new(alloc::alloc::alloc(Layout::new::<Stored<T>>()))?;
    let mut slot = Box::from_raw(slot.cast::<MaybeUninit<Stored<T>>>().as_ptr());
    let copy = head(app, screen, receipt, below)?;
    let value = value()?;
    slot.write(Stored { copy, value });
    Some(NonNull::new_unchecked(Box::into_raw(slot).cast()))
}

#[inline(never)]
unsafe fn head(
    app: &'static App,
    screen: &'static Screen,
    receipt: &Receipt,
    below: Raw,
) -> Option<Copy> {
    // capture lends an exclusive DetachedRows slot, or null for no underlay.
    let below = Detached::take(below.cast::<Detached>().as_mut());
    Some(Copy {
        screen,
        app,
        kept: layered::keep(*receipt).ok()?,
        pixels: None,
        below,
        orientation: target().glyphs.orientation,
        keep_for_artwork: false,
    })
}

// A later copy does not reach the recorder here.
#[inline(always)]
unsafe fn finish(copy: *mut Copy, first: First, out: Raw) -> bool {
    if first != First::Later && !xp_list_copy_prepare(copy.cast()) {
        xp_list_copy_release(copy.cast());
        return false;
    }
    adopt(copy, first, out);
    true
}

#[inline(never)]
unsafe fn adopt(copy: *mut Copy, _first: First, out: Raw) {
    #[cfg(feature = "sd-font-catalog")]
    if _first == First::Reader {
        // Reader exit clears kerning and ligatures. Binding the pixels
        // again need not restore either table used by the verified picture.
        let fonts = target().fonts;
        let tables =
            super::record::menu_tables(crate::font_sd::control(fonts), &(*fonts).builtin_ui);
        (*copy).keep_for_artwork = tables != 0;
    }
    #[cfg(feature = "sd-font-catalog")]
    if _first == First::ReaderPreview {
        (*copy).keep_for_artwork = true;
    }
    // Pixels that the rows below keep cannot be recorded again either.
    let repeat = (*copy)
        .below()
        .is_none_or(|below| below.rows().1.release_pixels.is_some());
    xp_native_splash_adopt(out, copy.cast(), if repeat { &REPEAT } else { &ONCE });
}

/// The operands that `capture` got, for the functions of the screen.
///
/// # Safety
/// `copy` comes from a `Screen` function of the same `T`.
pub(in crate::app) unsafe fn value<'a, T>(copy: *const c_void) -> (&'a Copy, &'a T) {
    let stored = &*copy.cast::<Stored<T>>();
    (&stored.copy, &stored.value)
}
/// The body of `Screen::destroy`.
pub(in crate::app) unsafe fn destroy<T>(copy: Raw) {
    drop(Box::from_raw(copy.cast::<Stored<T>>()));
}

#[no_mangle]
#[inline(never)]
unsafe extern "C" fn xp_list_copy_prepare(raw: Raw) -> bool {
    let copy = &mut *raw.cast::<Copy>();
    if copy.pixels.is_some() {
        return true;
    }
    let turn = copy.app.epub.render_orientation;
    let current = target().glyphs.orientation;
    turn(copy.orientation);
    let ready = copy.record().is_ok();
    turn(current);
    ready
}
#[no_mangle]
unsafe extern "C" fn xp_list_copy_release(raw: Raw) {
    ((*raw.cast::<Copy>()).screen.destroy)(raw);
}
#[no_mangle]
unsafe extern "C" fn xp_list_copy_drop_pixels(raw: Raw) {
    let copy = &mut *raw.cast::<Copy>();
    // Carry the message background into the artwork once. Parking the
    // background after copying it can then free the plan before decoding.
    if !core::mem::take(&mut copy.keep_for_artwork) {
        copy.drop_pixels();
    }
    if let Some(below) = copy.below() {
        let (owner, operations) = below.rows();
        if let Some(release) = operations.release_pixels {
            release(owner);
        }
    }
}
#[no_mangle]
unsafe extern "C" fn xp_list_copy_band(raw: Raw, first: i32, count: i32) -> *const u8 {
    let pixels = (*raw.cast::<Copy>()).pixels();
    if pixels.is_null() {
        return ptr::null();
    }
    xp_layered_band(pixels, first, count)
}
#[no_mangle]
unsafe extern "C" fn xp_list_copy_scratch(raw: Raw) -> *mut u8 {
    let pixels = (*raw.cast::<Copy>()).pixels();
    if pixels.is_null() {
        return ptr::null_mut();
    }
    xp_layered_scratch(pixels)
}
#[no_mangle]
unsafe extern "C" fn xp_list_copy_bytes(raw: Raw) -> usize {
    let pixels = (*raw.cast::<Copy>()).pixels();
    if pixels.is_null() {
        return 0;
    }
    xp_layered_bytes(pixels)
}
static REPEAT: Operations = Operations {
    band: xp_list_copy_band,
    release: xp_list_copy_release,
    prepare: Some(xp_list_copy_prepare),
    release_pixels: Some(xp_list_copy_drop_pixels),
    scratch: Some(xp_list_copy_scratch),
    bytes: Some(xp_list_copy_bytes),
    all_prepared: false,
};
static ONCE: Operations = Operations {
    prepare: None,
    release_pixels: None,
    ..REPEAT
};

/// A leaf and the texts that it does not find in flash.
struct Owned {
    leaf: Leaf,
    _text: Option<Box<[u8]>>,
}

/// The commands of a list with their leaves. The header repeats its status.
pub(in crate::app) struct Commands {
    commands: Box<[Command]>,
    leaves: Box<[MaybeUninit<Owned>]>,
    filled: usize,
    sample: Cell<Option<HeaderSample>>,
}
impl Drop for Commands {
    fn drop(&mut self) {
        for leaf in &mut self.leaves[..self.filled] {
            unsafe { leaf.assume_init_drop() }
        }
    }
}

fn resource(c: &Command) -> bool {
    matches!(
        Kind::from_byte(c.kind),
        Some(Kind::TextHandle | Kind::Bitmap | Kind::Page | Kind::HintText)
    )
}

unsafe fn array<T>(count: usize) -> Option<Box<[MaybeUninit<T>]>> {
    let layout = Layout::array::<MaybeUninit<T>>(count).ok()?;
    let data = if layout.size() == 0 {
        NonNull::dangling()
    } else {
        NonNull::new(alloc::alloc::alloc(layout).cast())?
    };
    Some(Box::from_raw(ptr::slice_from_raw_parts_mut(
        data.as_ptr(),
        count,
    )))
}

impl Commands {
    /// Copy the commands. The caller then gives one leaf for each command of `next`.
    /// Text of a scene arena is refused.
    #[inline(never)]
    pub(in crate::app) unsafe fn copy(
        commands: &[Command],
        sample: Option<HeaderSample>,
    ) -> Option<Self> {
        if commands.iter().any(|c| c.kind == Kind::Text as u8) {
            return None;
        }
        let mut copy = array::<Command>(commands.len())?;
        ptr::copy_nonoverlapping(commands.as_ptr(), copy.as_mut_ptr().cast(), commands.len());
        let copy = Box::from_raw(Box::into_raw(copy) as *mut [Command]);
        let count = commands.iter().filter(|c| resource(c)).count();
        Some(Self {
            commands: copy,
            leaves: array(count)?,
            filled: 0,
            sample: Cell::new(sample),
        })
    }

    /// The next command without a leaf. Its handle is the one of the screen.
    pub(in crate::app) fn next(&self) -> Option<&Command> {
        self.commands
            .iter()
            .filter(|c| resource(c))
            .nth(self.filled)
    }

    /// Own the leaf of `next`. Texts in flash are not copied.
    #[inline(never)]
    pub(in crate::app) unsafe fn push(&mut self, mut leaf: Leaf) -> Option<()> {
        let index = self.filled;
        let command = self
            .commands
            .iter_mut()
            .filter(|c| resource(c))
            .nth(index)?;
        let text = own(&mut leaf)?;
        self.leaves[index].write(Owned { leaf, _text: text });
        self.filled += 1;
        command.resource = self.filled as u32;
        Some(())
    }

    /// Record the commands again, as `Screen::record` has to do.
    #[inline(never)]
    pub(in crate::app) unsafe fn reproduce(
        &self,
        copy: &Copy,
        style: Style,
    ) -> Result<Again, Refusal> {
        let scene = Scene {
            commands: &self.commands,
            text: &[],
            interactions: &[],
            generation: 1,
            refresh: Refresh::None,
        };
        let recorder = Recorder {
            context: ptr::from_ref(self).cast_mut().cast(),
            valid: Some(xp_list_copy_valid),
            resource: Some(xp_list_copy_leaf),
            preview: ptr::null_mut(),
        };
        let style = Style {
            below: copy.below(),
            ..style
        };
        layered::reproduce(copy.app, &scene, &recorder, style, copy.receipt(), 0)
    }
}

/// The operands of a screen that needs nothing but its commands.
struct Described {
    commands: Commands,
    underlay: layered::Underlay,
}
static DESCRIBED: Screen = Screen {
    record: xp_list_copy_described,
    destroy: xp_list_copy_undescribed,
};

/// `capture` for a list that `leaf` describes completely, without rows below it.
#[inline(always)]
pub(in crate::app) unsafe fn described(
    app: &'static App,
    commands: &[Command],
    receipt: &Receipt,
    sample: Option<HeaderSample>,
    underlay: layered::Underlay,
    first: First,
    out: Raw,
    leaf: &mut dyn FnMut(&Command) -> Option<Leaf>,
) -> bool {
    capture(
        app,
        &DESCRIBED,
        receipt,
        ptr::null_mut(),
        first,
        out,
        || {
            let mut copy = Commands::copy(commands, sample)?;
            while let Some(command) = copy.next() {
                let leaf = leaf(command)?;
                copy.push(leaf)?;
            }
            Some(Described {
                commands: copy,
                underlay,
            })
        },
    )
}

#[no_mangle]
unsafe extern "C" fn xp_list_copy_described(raw: *const c_void, out: Raw) {
    let (copy, own) = value::<Described>(raw);
    let style = Style {
        underlay: own.underlay,
        ..Style::PLAIN
    };
    *out.cast::<Option<Again>>() = own.commands.reproduce(copy, style).ok();
}
#[no_mangle]
unsafe extern "C" fn xp_list_copy_undescribed(raw: Raw) {
    destroy::<Described>(raw);
}

/// Copy the texts of a leaf into one block. Each copy ends with a NUL.
unsafe fn own(leaf: &mut Leaf) -> Option<Option<Box<[u8]>>> {
    let mut header = [abi::Text::from_bytes(&[]); 2];
    let texts: &mut [abi::Text] = match leaf {
        Leaf::Text(text) => slice::from_mut(text),
        Leaf::Footer { labels, .. } => labels,
        Leaf::Custom(own) => slice::from_mut(&mut own.text),
        Leaf::Header(h) => {
            // The cut belongs to the live screen.
            h.cut = ptr::null_mut();
            for (text, from) in header.iter_mut().zip([h.title, h.trailing]) {
                if !from.is_null() {
                    *text = abi::Text::from_bytes(leaves::terminated(from));
                }
            }
            &mut header
        }
        Leaf::Caption {
            label, trailing, ..
        } => {
            for (text, from) in header.iter_mut().zip([*label, *trailing]) {
                if !from.is_null() {
                    *text = abi::Text::from_bytes(leaves::terminated(from));
                }
            }
            &mut header
        }
        Leaf::Nothing | Leaf::Icon { .. } => return Some(None),
    };
    for text in texts.iter_mut().filter(|t| t.len == 0) {
        text.data = c"".as_ptr().cast();
    }
    let live = |t: &abi::Text| t.len != 0 && !(XP_APP_TEXT_FACTS.flash)(t.data);
    let bytes: usize = texts.iter().filter(|t| live(t)).map(|t| t.len + 1).sum();
    let mut block = None;
    if bytes != 0 {
        let mut store = array::<u8>(bytes)?;
        let mut at = store.as_mut_ptr().cast::<u8>();
        for text in texts.iter_mut().filter(|t| live(t)) {
            ptr::copy_nonoverlapping(text.data, at, text.len);
            at.add(text.len).write(0);
            text.data = at;
            at = at.add(text.len + 1);
        }
        block = Some(Box::from_raw(Box::into_raw(store) as *mut [u8]));
    }
    let pair = match leaf {
        Leaf::Header(h) => [&mut h.title, &mut h.trailing],
        Leaf::Caption {
            label, trailing, ..
        } => [label, trailing],
        _ => return Some(block),
    };
    for (to, text) in pair.into_iter().zip(&header) {
        if !to.is_null() {
            *to = text.data;
        }
    }
    Some(block)
}

#[no_mangle]
unsafe extern "C" fn xp_list_copy_valid(raw: Raw, handle: u32, generation: u32) -> bool {
    let copy = &*raw.cast::<Commands>();
    generation == 1 && (1..=copy.filled).contains(&(handle as usize))
}
#[no_mangle]
unsafe extern "C" fn xp_list_copy_leaf(
    raw: Raw,
    plan: *mut Plan,
    command: &Command,
    clip: Rect,
    _: *const u8,
    _: usize,
) -> bool {
    let copy = &*raw.cast::<Commands>();
    let Some(owned) = copy.leaves[..copy.filled].get((command.resource as usize).wrapping_sub(1))
    else {
        return false;
    };
    let mut sample = copy.sample.get();
    let drawn = leaves::draw(
        plan,
        command,
        clip,
        &owned.assume_init_ref().leaf,
        &mut sample,
    );
    copy.sample.set(sample);
    drawn
}
