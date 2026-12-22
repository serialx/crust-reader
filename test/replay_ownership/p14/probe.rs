#![allow(dead_code)]
mod scene;
use core::{
    cell::UnsafeCell,
    ffi::c_void,
    ptr::{self, NonNull},
};
use scene::Command;

type Use = Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>;
type Replay = unsafe extern "C" fn(*mut c_void, Use, *mut c_void, *mut c_void, bool) -> bool;
type History = u32;
#[repr(C)]
struct SceneView {
    commands: *const Command,
    text: *const u8,
    interactions: *const u8,
    generation: u32,
    command_count: u16,
    text_len: u16,
    interaction_count: u16,
    refresh: u8,
    reserved: u8,
}
#[repr(C)]
struct Paint {
    context: *mut c_void,
    clear: Option<extern "C" fn()>,
    text: Option<extern "C" fn()>,
    resource_valid: Option<unsafe extern "C" fn(*mut c_void, u32, u32) -> u8>,
    resource: Option<extern "C" fn()>,
}
struct Frame {
    commands: [Command; 2],
    paint: bool,
}
struct Home {
    receipt: UnsafeCell<[u64; 10]>,
    render: UnsafeCell<Frame>,
    identities: UnsafeCell<()>,
    services: (),
}
impl Home {
    fn release_masks(&self) {
        unsafe { (*self.render.get()).paint = false }
    }
}
struct PaintContext<'a> {
    state: &'a mut bool,
    identities: &'a (),
    services: (),
}
impl PaintContext<'_> {
    fn valid(_: *mut c_void, handle: u32, generation: u32) -> u8 {
        u8::from(handle == 1 && generation == 1)
    }
}
mod app {
    use super::*;
    include!("bands.rs");
    #[no_mangle]
    unsafe extern "C" fn cached(ctx: Raw) -> bool {
        let b = &*ctx.cast::<Bindings>();
        let state = &*b.source.cast::<PaintContext>();
        assert!(!*state.state || b.live);
        *state.state
    }
    #[no_mangle]
    unsafe extern "C" fn restore(owner: &Home) {
        restore_cover_underlay(owner)
    }
    #[no_mangle]
    unsafe extern "C" fn record(scene: &SceneView) -> *mut Home {
        let home = Box::new(Home {
            receipt: UnsafeCell::new([0; 10]),
            render: UnsafeCell::new(Frame {
                commands: [*scene.commands, *scene.commands.add(1)],
                paint: true,
            }),
            identities: UnsafeCell::new(()),
            services: (),
        });
        let mut state = true;
        let mut context = PaintContext {
            state: &mut state,
            identities: &(),
            services: (),
        };
        let mut paint: Paint = core::mem::zeroed();
        paint.context = ptr::from_mut(&mut context).cast();
        if prepare(scene, &paint, &home, &mut 0, ptr::null_mut()).is_none() {
            return ptr::null_mut();
        }
        Box::into_raw(home)
    }
    #[no_mangle]
    unsafe extern "C" fn leave(owner: *mut Home) {
        let home = Box::from_raw(owner);
        forget(&home);
    }
}
