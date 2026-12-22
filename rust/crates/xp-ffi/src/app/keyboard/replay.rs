//! The locked activity lends its last rendered image only at capture. The
//! detached recipe can regenerate pixels after both activity and strip are gone.
extern crate alloc;
use super::*;
use crate::app::{
    epub::band_geometry::BandGeometry,
    scene::{
        self,
        list::{self, Operations, Replay, Rows, Use},
    },
    stable_owner::allocate,
    Target,
};
use alloc::boxed::Box;
use core::mem::{size_of, MaybeUninit};
use xp_ui::keyboard::owner::{KeyPainter, KeyboardImage};

type Raw = *mut c_void;
type Receipt = [MaybeUninit<u32>; 13];

#[repr(C)]
pub(super) struct Binding {
    slot: Raw,
    replay: Replay,
    pixels: *mut Pixels,
}

impl Binding {
    pub(super) fn new(slot: Raw) -> Self {
        Self {
            slot,
            replay: xp_keyboard_replay,
            pixels: ptr::null_mut(),
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct Pixels {
    owner: Raw,
    operations: *const Operations,
}

impl Drop for Pixels {
    fn drop(&mut self) {
        if let Some(ops) = unsafe { self.operations.as_ref() } {
            unsafe { (ops.release)(self.owner) }
        }
    }
}

struct Recipe {
    original: Receipt,
    pixels: Pixels,
    image: Box<KeyboardImage<NativeMemory>>,
    orientation: u8,
    stride: usize,
    height: usize,
}

const _: () = {
    assert!(size_of::<Binding>() == 12 && size_of::<Pixels>() == 8);
    assert!(size_of::<Receipt>() == 52 && size_of::<Recipe>() == 76);
};

static KEYBOARD: Operations = Operations {
    band: xp_keyboard_band,
    release: xp_keyboard_release,
    prepare: Some(xp_keyboard_prepare),
    release_pixels: Some(xp_keyboard_release_pixels),
    scratch: None,
    bytes: None,
    all_prepared: false,
};

// The renderer pins the source under the render lock. Only the current
// keyboard may supply the receipt prefix and the matching image.
#[inline(never)]
unsafe fn capture(slot: Raw) -> Option<Box<Recipe>> {
    let Target::Keyboard(k) = app()?.navigation.current()? else {
        return None;
    };
    let keyboard = k.as_ref();
    if keyboard.host().object.as_ptr() != slot {
        return None;
    }
    // Reserve the recipe before copying the image, as on the activity path.
    // No partially initialized owner escapes if the image copy fails.
    let mut storage = allocate::<MaybeUninit<Recipe>>(|p| p.write(MaybeUninit::uninit()))?;
    let image = keyboard.last_image()?;
    let panel = BandGeometry::current();
    storage.write(Recipe {
        original: slot.cast::<Receipt>().read(),
        pixels: Pixels::default(),
        image,
        orientation: list::target().glyphs.orientation,
        stride: panel.stride,
        height: panel.height,
    });
    Some(storage.assume_init())
}

#[no_mangle]
unsafe extern "C" fn xp_keyboard_replay(
    slot: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    _repeat: bool,
) -> bool {
    if visit.is_some() != out.is_null() {
        return false;
    }
    let Some(mut recipe) = capture(slot) else {
        return false;
    };
    let raw = ptr::from_mut(&mut *recipe).cast();
    if !xp_keyboard_prepare(raw) {
        return false;
    }
    if let Some(visit) = visit {
        let mut rows = Rows {
            owner: raw,
            paint: xp_keyboard_paint,
            popup: None,
            scratch: ptr::null_mut(),
        };
        visit(context, &mut rows);
    } else {
        list::xp_native_splash_adopt(out, Box::into_raw(recipe).cast(), &KEYBOARD);
    }
    true
}

// A detached handle owns one recipe. Band reads are serialized, and its
// returned strip expires on the next read, pixel release or final release.
#[no_mangle]
unsafe extern "C" fn xp_keyboard_band(raw: Raw, first: i32, count: i32) -> *const u8 {
    let recipe = &*raw.cast::<Recipe>();
    let Some(ops) = recipe.pixels.operations.as_ref() else {
        return ptr::null();
    };
    if first < 0 || !(1..=80).contains(&count) || first as usize + count as usize > recipe.height {
        return ptr::null();
    }
    (ops.band)(recipe.pixels.owner, first, count)
}

#[no_mangle]
unsafe extern "C" fn xp_keyboard_paint(raw: Raw, dest: *mut u8, first: i32, count: i32) -> bool {
    let pixels = xp_keyboard_band(raw, first, count);
    if pixels.is_null() || dest.is_null() {
        return false;
    }
    ptr::copy(
        pixels,
        dest,
        (*raw.cast::<Recipe>()).stride * count as usize,
    );
    true
}

#[no_mangle]
unsafe extern "C" fn xp_keyboard_release(raw: Raw) {
    drop(Box::from_raw(raw.cast::<Recipe>()));
}

#[no_mangle]
unsafe extern "C" fn xp_keyboard_release_pixels(raw: Raw) {
    (*raw.cast::<Recipe>()).pixels = Pixels::default();
}

#[no_mangle]
unsafe extern "C" fn xp_keyboard_prepare(raw: Raw) -> bool {
    let recipe = &mut *raw.cast::<Recipe>();
    if !recipe.pixels.operations.is_null() {
        return true;
    }
    let Some(app) = app() else {
        return false;
    };
    let saved = list::target().glyphs.orientation;
    (app.epub.render_orientation)(recipe.orientation);
    let mut binding = Binding::new(ptr::from_mut(&mut recipe.original).cast());
    binding.pixels = &mut recipe.pixels;
    let prepared = rebuild(app, &recipe.image, &mut binding);
    (app.epub.render_orientation)(saved);
    prepared
}

struct Painter(&'static abi::Resources);
impl KeyPainter for Painter {
    fn draw_chrome(&self, c: &Command, clip: Rect, title: &[u8]) {
        unsafe { chrome(self.0, ptr::null_mut(), c, clip, title) };
    }
    fn draw_key(&self, c: &Command, key: &PaintKey, layout: u8, symbols: bool, abc: bool) {
        unsafe { paint::key(self.0, c, key, layout, symbols, abc) };
    }
    fn draw_text(&self, c: &Command, clip: Rect, text: &[u8]) {
        unsafe { self.0.draw_text(c, clip, abi::Text::from_terminated(text)) };
    }
}

#[inline(never)]
unsafe fn rebuild(app: &App, image: &KeyboardImage<NativeMemory>, binding: &mut Binding) -> bool {
    unsafe extern "C" fn valid(ctx: *mut c_void, id: u32, generation: u32) -> u8 {
        u8::from((*ctx.cast::<&mut dyn Resources>()).valid(id, generation))
    }
    unsafe extern "C" fn draw(ctx: *mut c_void, _: *const GlyphTarget, c: *const Command, r: Rect) {
        (*ctx.cast::<&mut dyn Resources>()).paint(&*c, r);
    }
    image
        .rebuild(
            &xp_keyboard_layouts(),
            &metrics(app.resources),
            &Painter(app.resources),
            |scene, title, mut bindings| {
                let paint = Paint {
                    context: ptr::from_mut(&mut bindings).cast(),
                    clear: None,
                    text: None,
                    resource_valid: Some(valid),
                    resource: Some(draw),
                };
                scene::xp_native_simple_band_prepare(
                    scene::SimpleScreen::Keyboard,
                    title.as_ptr(),
                    0,
                    &scene::wire(scene),
                    &paint,
                    ptr::from_mut(binding).cast(),
                );
                !(*binding.pixels).operations.is_null()
            },
        )
        .unwrap_or(false)
}
