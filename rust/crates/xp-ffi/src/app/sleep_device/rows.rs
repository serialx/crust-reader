//! The shared renderer owns the individual list, reader and keyboard recipes.
//! Move the same owner and its existing operations across the guard. No strip copy.
use super::*;
use core::{ptr, slice};
use xp_ui::boot::sleep::{Capture, Source};

type Use = unsafe extern "C" fn(Raw, *mut Presentation);
type Replay = unsafe extern "C" fn(Raw, Option<Use>, Raw, Raw, bool) -> bool;
#[repr(C)]
struct Presentation {
    owner: Raw,
    paint: unsafe extern "C" fn(Raw, *mut u8, i32, i32) -> bool,
    popup: Option<unsafe extern "C" fn(Raw, Raw) -> bool>,
    scratch: *mut u8,
}
// Common prefix of DetachedRows::Operations. The optional plan charge and
// allBandsPrepared tail belong to native composition only.
#[repr(C)]
struct Operations {
    band: unsafe extern "C" fn(Raw, i32, i32) -> *const u8,
    release: unsafe extern "C" fn(Raw),
    prepare: Option<unsafe extern "C" fn(Raw) -> bool>,
    release_pixels: Option<unsafe extern "C" fn(Raw)>,
    scratch: Option<unsafe extern "C" fn(Raw) -> *mut u8>,
}
#[repr(C)]
struct Displayed {
    owner: Raw,
    replay: Replay,
}
extern "C" {
    fn xp_native_sleep_capture(
        quick: bool,
        repeat: bool,
        owner: *mut Raw,
        ops: *mut *const Operations,
    ) -> bool;
    fn xp_native_sleep_publish(owner: Raw, replay: Replay);
    fn xp_native_sleep_displayed() -> *const Displayed;
    fn xp_native_sleep_unpublish(owner: Raw);
}

pub(super) struct Pixels {
    owner: Raw,
    ops: &'static Operations,
}
impl Drop for Pixels {
    fn drop(&mut self) {
        unsafe { (self.ops.release)(self.owner) }
    }
}
pub(super) struct Detached(Option<Pixels>);
impl Recipe for Detached {
    type Pixels = Pixels;
    fn prepare_existing(p: &mut Pixels) -> bool {
        p.ops.prepare.is_none_or(|f| unsafe { f(p.owner) })
    }
    fn rebuild(&mut self) -> Option<Pixels> {
        let mut p = self.0.take()?;
        Self::prepare_existing(&mut p).then_some(p)
    }
    fn release_pixels(&mut self, p: Pixels) {
        // Only repeatable captures enter this branch.
        unsafe { (p.ops.release_pixels.unwrap())(p.owner) }
        self.0 = Some(p);
    }
    #[cfg(not(feature = "display-uc8253"))]
    fn band(_: &mut Pixels, _: i32, _: i32) -> Option<&[u8]> {
        None
    }
    #[cfg(feature = "display-uc8253")]
    fn band(p: &mut Pixels, first: i32, count: i32) -> Option<&[u8]> {
        let panel = geometry();
        if first < 0 || !(1..=80).contains(&count) || first > panel.height as i32 - count {
            return None;
        }
        unsafe {
            let src = (p.ops.band)(p.owner, first, count);
            (!src.is_null()).then(|| slice::from_raw_parts(src, panel.stride * count as usize))
        }
    }
}
pub(super) fn capture(kind: Capture) -> Option<Previous> {
    let (mut owner, mut ops) = (ptr::null_mut(), ptr::null());
    unsafe {
        if !xp_native_sleep_capture(
            kind == Capture::Quick,
            kind == Capture::Repeat,
            &mut owner,
            &mut ops,
        ) {
            return None;
        }
        let p = Pixels {
            owner,
            ops: ops.as_ref()?,
        };
        Some(if p.ops.release_pixels.is_some() {
            Rows::Repeatable {
                pixels: Some(p),
                recipe: Detached(None),
            }
        } else {
            Rows::Fixed(p)
        })
    }
}
pub(super) fn scratch(rows: &Previous) -> *mut u8 {
    match rows {
        Rows::Fixed(p)
        | Rows::Repeatable {
            pixels: Some(p), ..
        } => p
            .ops
            .scratch
            .map_or(ptr::null_mut(), |f| unsafe { f(p.owner) }),
        _ => ptr::null_mut(),
    }
}

#[export_name = "xp_sleep_paint"]
unsafe extern "C" fn paint(raw: Raw, dest: *mut u8, first: i32, count: i32) -> bool {
    let Some(bytes) = (&mut *raw.cast::<Previous>()).band(first, count) else {
        return false;
    };
    if dest.cast_const() != bytes.as_ptr() {
        ptr::copy_nonoverlapping(bytes.as_ptr(), dest, bytes.len())
    }
    true
}
#[export_name = "xp_sleep_replay"]
unsafe extern "C" fn replay(
    owner: Raw,
    visitor: Option<Use>,
    context: Raw,
    _out: Raw,
    _repeat: bool,
) -> bool {
    let (Some(entry), Some(visit)) = (owner.cast::<Entry<Detached>>().as_mut(), visitor) else {
        return false;
    };
    entry.replay(|rows| {
        let mut source = Presentation {
            owner: ptr::from_mut(rows).cast(),
            paint,
            popup: None,
            scratch: scratch(rows),
        };
        visit(context, &mut source);
    })
}
pub(super) fn publish(entry: Raw) {
    unsafe { xp_native_sleep_publish(entry, replay) }
}
pub(super) fn unpublish(entry: Raw) {
    unsafe { xp_native_sleep_unpublish(entry) }
}
pub(super) fn identity(entry: Raw) -> Source {
    Source {
        owner: entry.cast(),
        replay: replay as *const (),
    }
}
pub(super) fn displayed() -> Option<Source> {
    let source = unsafe { xp_native_sleep_displayed().as_ref()? };
    Some(Source {
        owner: source.owner.cast(),
        replay: source.replay as *const (),
    })
}
