//! The surface owns the path until exit. Only a repeatable capture of a
//! temporary cover needs to keep that file alive after the page is gone.
use super::*;
use crate::app::{
    scene::{
        self,
        list::{self, Operations, Use},
    },
    startup::replay::{Binding, Delivery},
};

type Raw = *mut c_void;

#[repr(C)]
struct CopyRequest {
    cover: *mut *mut Cover,
    frozen: bool,
}

#[repr(C)]
struct Cover {
    owner: Raw,
    operations: *const Operations,
    storage: Raw,
}

extern "C" {
    fn xp_native_details_loan(
        surface: Raw,
        scene: *mut ffi::SceneView,
        temporary: *mut bool,
        prepared: *mut bool,
    ) -> bool;
    fn xp_native_details_unlink(storage: Raw);
    fn xp_native_details_release(storage: Raw);
}

pub(super) unsafe fn prepare<T>(
    surface: Raw,
    args: &T,
    scene: &ffi::SceneView,
    delivery: *mut Delivery,
) -> Raw {
    let mut binding = Binding {
        slot: surface,
        replay: xp_details_replay,
        delivery,
    };
    scene::xp_native_simple_band_prepare(
        scene::SimpleScreen::Details,
        ptr::from_ref(args).cast(),
        size_of::<T>(),
        scene,
        ptr::null(),
        ptr::from_mut(&mut binding).cast(),
    )
}

use cover::COVER;

#[no_mangle]
unsafe extern "C" fn xp_details_replay(
    surface: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if surface.is_null() || visit.is_some() != out.is_null() {
        return false;
    }
    let mut scene = core::mem::zeroed::<ffi::SceneView>();
    let (mut temporary, mut frozen) = (false, false);
    if !xp_native_details_loan(surface, &mut scene, &mut temporary, &mut frozen)
        || !(1..=COMMANDS).contains(&scene.command_count)
    {
        return false;
    }
    scene.generation = 1;
    let repeat = repeat && !out.is_null();
    let mut cover = ptr::null_mut();
    let request = CopyRequest {
        cover: if repeat && temporary {
            &mut cover
        } else {
            ptr::null_mut()
        },
        frozen,
    };
    let mut rows = Delivery {
        visit,
        context,
        out,
        repeat,
        delivered: false,
    };
    prepare(surface, &request, &scene, &mut rows);
    if !cover.is_null() {
        list::xp_native_splash_adopt(out, cover.cast(), &COVER);
    }
    rows.delivered
}

mod cover {
    use super::*;

    pub(super) static COVER: Operations = Operations {
        band: xp_details_band,
        release: xp_details_release,
        prepare: Some(xp_details_prepare),
        release_pixels: Some(xp_details_release_pixels),
        scratch: None,
        bytes: None,
        all_prepared: false,
    };

    #[no_mangle]
    unsafe extern "C" fn xp_details_band(raw: Raw, first: i32, count: i32) -> *const u8 {
        let cover = &*raw.cast::<Cover>();
        ((*cover.operations).band)(cover.owner, first, count)
    }

    #[no_mangle]
    unsafe extern "C" fn xp_details_release_pixels(raw: Raw) {
        let cover = &*raw.cast::<Cover>();
        if let Some(release) = (*cover.operations).release_pixels {
            release(cover.owner);
        }
    }

    #[no_mangle]
    unsafe extern "C" fn xp_details_prepare(raw: Raw) -> bool {
        let cover = &mut *raw.cast::<Cover>();
        let Some(ops) = cover.operations.as_ref() else {
            return false;
        };
        if let Some(prepare) = ops.prepare {
            if !prepare(cover.owner) {
                // DetachedRows::prepare resets the inner list before its caller
                // resets the outer file loan.
                cover.operations = ptr::null();
                (ops.release)(cover.owner);
                return false;
            }
        }
        true
    }

    #[no_mangle]
    unsafe extern "C" fn xp_details_release(raw: Raw) {
        let Cover {
            owner,
            operations,
            storage,
        } = raw.cast::<Cover>().read();
        xp_native_details_unlink(storage);
        if let Some(ops) = operations.as_ref() {
            (ops.release)(owner);
        }
        xp_native_details_release(storage);
    }
}
