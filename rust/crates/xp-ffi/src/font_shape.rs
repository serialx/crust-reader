//! Shaping of Indic text for the text painters, see `xp_shape`.

mod device;

use crate::font_registry::{family, Owner};
use core::ffi::c_void;
use device::with_engine;
use xp_core::textm::native::Provider;
use xp_shape::{
    scripts::contains_indic,
    service::Shaping,
    shaper::reorder::reorder_for_display,
    text::{visual, Bytes},
};

/// The text as it is drawn: `text` itself or what was written to `out`. The stack audit takes
/// this symbol for the start of the shaper.
#[no_mangle]
#[inline(never)]
unsafe fn xp_shape_visual<'a>(
    provider: &Provider,
    id: i32,
    style: u8,
    text: &'a [u8],
    out: &'a mut Bytes,
) -> &'a [u8] {
    visual(text, out, contains_indic, |text, out| {
        // SAFETY: as this function.
        let shaped = unsafe { shape(provider, id, style, text, out) };
        shaped || reorder(text, out)
    })
}

/// Not inlined: its frame would lie above the shaper.
#[inline(never)]
fn reorder(text: &[u8], out: &mut Bytes) -> bool {
    reorder_for_display(text, out)
}

/// # Safety
/// The provider and what it refers to are live.
#[inline(never)]
unsafe fn shape(provider: &Provider, id: i32, style: u8, text: &[u8], out: &mut Bytes) -> bool {
    #[cfg(feature = "display-uc8253")]
    let provider = crate::page_render::gray::shaping_provider(provider);
    if !core::ptr::fn_addr_eq(
        provider.family,
        family as unsafe extern "C" fn(*mut c_void, i32, *mut _),
    ) {
        return false;
    }
    let owner = provider.context.cast::<Owner>();
    let mut shaped = false;
    if let Some(actual) = crate::font_sd::resolve(owner, id, style & 3) {
        if let Some(face) = crate::font_sd::control(owner).face(id) {
            let (path, style) = (face.path(), u32::from(actual));
            shaped =
                with_engine(|shaping| shaping.shape_card(path, style, text, out)) == Some(true);
        }
    }
    #[cfg(feature = "vector-fonts")]
    if let Some((font, scale)) = crate::font_vector::shape_source(owner, id, style) {
        let mut file = device::OpenFile::vector(font.file, font.size, font.data, font.length);
        shaped =
            with_engine(|shaping| shaping.shape_file(&mut file, scale, text, out)) == Some(true);
    }
    shaped
}

/// Shape Indic text in the language of the book, as fonts can draw a script
/// differently per language. It stays set until the next section layout.
pub(crate) fn set_language(bcp47: &[u8]) {
    with_engine(|shaping| shaping.set_language(bcp47));
}

/// Free the kept shapers with their tables, plans and shaped runs. They must go
/// before a font file changes. The next Indic text builds what it needs.
#[inline(never)]
pub(crate) fn release() {
    with_engine(Shaping::release);
}

/// While a scope is live, a font that failed to load for lack of memory waits
/// before it loads again. Shapers can outlive the scope, see `xp_shape::service`.
pub(crate) struct Scope(());
impl Scope {
    pub(crate) fn begin() -> Self {
        with_engine(Shaping::begin_scope);
        Self(())
    }
}
impl Drop for Scope {
    fn drop(&mut self) {
        with_engine(Shaping::end_scope);
    }
}
