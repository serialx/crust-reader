extern crate alloc;
use super::{
    home_books, view, Bitmap, Command, GlyphTarget, Home, Paint, PaintContext, Rect, Resource,
    SceneView,
};
use crate::app::{
    column_damage::History,
    scene::list::{Replay, Use},
};
use crate::{font_registry::Owner, ui_plan::files};
use core::{
    ffi::{c_char, c_void},
    ptr::{self, NonNull},
};

mod navigation;
mod sleep;
pub(super) use navigation::handoff;

#[repr(C)]
struct Leaf {
    text: *const c_char,
    labels: [*const c_char; 4],
}

type Raw = *mut c_void;

// Only the native list service constructs and reads the prefix, including
// its mutable popup slots. The render lock pins both parts until forget.
#[repr(C)]
struct Receipt {
    list: [core::mem::MaybeUninit<u32>; 13],
    signature: u32,
    count: u16,
}

const _: () = {
    assert!(size_of::<Receipt>() <= size_of::<[Command; 2]>());
    assert!(align_of::<Receipt>() <= align_of::<Command>());
};

extern "C" {
    fn xp_native_home_band_prepare(
        scene: *const SceneView,
        resources: *const Paint,
        owner: *const c_void,
        slot: Raw,
        history: Raw,
        cut: *mut Command,
        replay: Replay,
        signature: *mut u32,
    ) -> Raw;
    fn xp_native_home_current(owner: *const c_void, expected: Replay) -> *const c_void;
    fn xp_native_home_restore_cover_underlay(slot: *const c_void);
    fn xp_native_home_band_forget(owner: *const c_void);
    fn xp_native_home_band_replay(
        slot: *const c_void,
        signature: u32,
        scene: *const SceneView,
        resources: *const Paint,
        visit: Use,
        context: Raw,
        out: Raw,
        repeat: bool,
    ) -> bool;
    fn xp_native_home_band_release(owner: *mut c_void);
}

pub(super) struct Metrics(*const Owner);

impl Metrics {
    pub(super) fn previous(&self, commands: &[Command]) -> Command {
        let epoch =
            unsafe { (*(*self.0).registry.generation).load(core::sync::atomic::Ordering::Acquire) };
        commands
            .first()
            .filter(|c| c.generation != 0 && c.generation == epoch)
            .copied()
            .unwrap_or_default()
    }
    pub(super) fn begin(home: &Home) -> Option<Self> {
        // The render lock covers menu fitting, recording and binding.
        unsafe {
            let owner = home.services.font_owner.get().cast();
            files::xp_font_files_begin(owner).then(|| Self(owner))
        }
    }
}

impl Drop for Metrics {
    fn drop(&mut self) {
        unsafe { files::xp_font_files_cancel(self.0) }
    }
}

struct Bindings {
    live: bool,
    source: *mut c_void,
}

pub(super) struct Presentation {
    native: NonNull<c_void>,
}

impl Drop for Presentation {
    fn drop(&mut self) {
        unsafe { xp_native_home_band_release(self.native.as_ptr()) };
    }
}

// Native recording resolves every resource before returning.
fn resources(bindings: &mut Bindings) -> Paint {
    Paint {
        context: ptr::from_mut(bindings).cast(),
        resource_valid: Some(valid),
        resource: None,
        text: None,
        clear: None,
    }
}

// Check renderer identity before reading even the Home arena address.
// Inlining this guard keeps the linked X3 Wi-Fi toast routes at their ceilings.
#[inline(always)]
unsafe fn current(owner: *const Home) -> Option<NonNull<Receipt>> {
    let slot = NonNull::new(xp_native_home_current(owner.cast(), xp_home_replay).cast_mut())?;
    (slot.as_ptr() == (*owner).receipt.get().cast()).then(|| slot.cast())
}

pub(super) fn restore_cover_underlay(home: &Home) {
    unsafe {
        if let Some(slot) = current(home) {
            xp_native_home_restore_cover_underlay(slot.as_ptr().cast());
        }
    }
}

pub(super) fn forget(home: &Home) {
    unsafe { xp_native_home_band_forget(ptr::from_ref(home).cast()) };
}

pub(super) unsafe fn prepare(
    scene: &SceneView,
    original: &Paint,
    home: &Home,
    history: &mut History,
    cut: *mut Command,
) -> Option<Presentation> {
    let mut bindings = Bindings {
        source: original.context,
        live: true,
    };
    let slot = home.receipt.get().cast::<Receipt>();
    let native = NonNull::new(unsafe {
        xp_native_home_band_prepare(
            scene,
            &resources(&mut bindings),
            ptr::from_ref(home).cast(),
            slot.cast(),
            ptr::from_mut(history).cast(),
            cut,
            xp_home_replay,
            ptr::addr_of_mut!((*slot).signature),
        )
    })?;
    ptr::addr_of_mut!((*slot).count).write(scene.command_count);
    Some(Presentation { native })
}

#[no_mangle]
unsafe extern "C" fn xp_home_replay(
    owner: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if owner.is_null() || visit.is_some() != out.is_null() {
        return false;
    }
    let Some(slot) = current(owner.cast()) else {
        return false;
    };
    let receipt = slot.as_ptr();
    let delivery = Delivery {
        slot: receipt.cast(),
        signature: (*receipt).signature,
        visit,
        context,
        out,
        repeat,
    };
    delivery.replay(&*owner.cast(), (*receipt).count)
}

struct Delivery {
    slot: *const c_void,
    signature: u32,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
}

impl Delivery {
    unsafe fn replay(self, home: &Home, count: u16) -> bool {
        let detached = !self.out.is_null();
        if detached {
            home.release_masks();
        }
        let frame = unsafe { &mut *home.render.get() };
        if count == 0 || usize::from(count) > frame.commands.len() {
            return false;
        }
        let scene = SceneView {
            commands: frame.commands.as_ptr(),
            text: ptr::null(),
            interactions: ptr::null(),
            generation: 1,
            command_count: count,
            text_len: 0,
            interaction_count: 0,
            refresh: 0,
            reserved: 0,
        };
        let mut context = PaintContext {
            state: &mut frame.paint,
            identities: unsafe { &*home.identities.get() },
            services: home.services,
        };
        let mut bindings = Bindings {
            source: ptr::from_mut(&mut context).cast(),
            live: !detached,
        };
        // A failed sleep copy can still supply one frozen plan. Both attempts
        // resolve art from the same detached bindings, never the visit cache.
        let paint = resources(&mut bindings);
        let deliver = |repeat| {
            xp_native_home_band_replay(
                self.slot,
                self.signature,
                &scene,
                &paint,
                self.visit,
                self.context,
                self.out,
                repeat,
            )
        };
        (detached && self.repeat && deliver(true)) || deliver(false)
    }
}

unsafe extern "C" fn valid(ctx: *mut c_void, handle: u32, generation: u32) -> u8 {
    unsafe { PaintContext::valid((*ctx.cast::<Bindings>()).source, handle, generation) }
}

fn ribbon_spans(r: Rect, mut emit: impl FnMut(i32, i32, i32)) {
    let (x, y, w, h) = (
        i32::from(r.x),
        i32::from(r.y),
        i32::from(r.w),
        i32::from(r.h),
    );
    let points = [
        (x, y),
        (x + w, y),
        (x + w, y + h),
        (x + w / 2, y + h - h / 3),
        (x, y + h),
    ];
    for row in y + 1..=y + h {
        let mut cross = [0; 5];
        let mut used = 0;
        let mut prior = points[4];
        for here in points {
            if (here.1 < row && prior.1 >= row) || (prior.1 < row && here.1 >= row) {
                cross[used] = here.0 + (row - here.1) * (prior.0 - here.0) / (prior.1 - here.1);
                used += 1;
            }
            prior = here;
        }
        cross[..used].sort_unstable();
        for pair in cross[..used].chunks_exact(2) {
            emit(pair[0], row, pair[1] - pair[0] + 1);
        }
    }
}
