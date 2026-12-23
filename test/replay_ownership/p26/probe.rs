//! Bind the live recipe to the scripted world, and run the live attempt loop over it.
#[path = "../../../rust/crates/xp-ui/src/scene.rs"]
#[allow(dead_code)]
mod scene;
mod handles {
    include!("handles.rs");
}
#[path = "recipe.rs"]
mod recipe;

use core::ffi::{c_char, c_void, CStr};
use core::ptr;
use recipe::*;
use std::marker::PhantomData;

type Raw = *mut c_void;

/// One plus an offset into the shared world, or zero.
#[repr(transparent)]
pub struct Ptr<T>(u32, PhantomData<*mut T>);
impl<T> Clone for Ptr<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Ptr<T> {}
impl<T> PartialEq for Ptr<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<T> Ptr<T> {
    pub fn new(p: *const T) -> Self {
        if p.is_null() {
            return Self::null();
        }
        let offset = p as usize - unsafe { p26_space() } as usize;
        assert!(offset < 1 << 16);
        Self(offset as u32 + 1, PhantomData)
    }
    pub fn null() -> Self {
        Self(0, PhantomData)
    }
    pub fn get(self) -> *mut T {
        if self.is_null() {
            return ptr::null_mut();
        }
        unsafe { p26_space().add(self.0 as usize - 1).cast() }
    }
    pub fn is_null(self) -> bool {
        self.0 == 0
    }
}
pub type Replay = u32;
const REPLAY: Replay = 0x7e57;

#[repr(C)]
struct Scene {
    commands: *const scene::Command,
    text: *const u8,
    interactions: *const c_void,
    generation: u32,
    command_count: u16,
    text_len: u16,
    interaction_count: u16,
    refresh: u8,
    reserved: u8,
}
impl Scene {
    fn new(commands: &[scene::Command]) -> Self {
        Self {
            commands: commands.as_ptr(),
            text: ptr::null(),
            interactions: ptr::null(),
            generation: 1,
            command_count: commands.len() as u16,
            text_len: 0,
            interaction_count: 0,
            refresh: 0,
            reserved: 0,
        }
    }
}
type Valid = unsafe extern "C" fn(Raw, u32, u32) -> bool;
type Draw =
    unsafe extern "C" fn(Raw, Raw, *const scene::Command, scene::Rect, *const u8, usize) -> bool;
#[repr(C)]
struct Recorder {
    context: Raw,
    valid: Valid,
    resource: Draw,
    preview: Raw,
}

extern "C" {
    fn p26_space() -> *mut u8;
    fn p26_layers() -> bool;
    fn p26_commands(bytes: usize) -> bool;
    fn p26_generation() -> u32;
    fn p26_orientation() -> u8;
    fn p26_degraded();
    fn p26_selection(dialog: Raw) -> i32;
    fn p26_image() -> u32;
    fn p26_page(actions: *mut Actions, image: *mut u32) -> bool;
    fn p26_borrow(source: *const Source) -> bool;
    fn p26_scope(resources: bool);
    fn p26_unscope();
    fn p26_message(text: *const u8);
    fn p26_progress(text: *const u8, value: u8);
    fn p26_dialog(dialog: Raw, selection: i32);
    fn p26_text(command: *const scene::Command, text: *const c_char);
    fn p26_icon(icon: u32);
    fn p26_scene(plan: Raw, scene: *const Scene, recorder: *const Recorder) -> bool;
    fn p26_panel(width: *mut u16, height: *mut u16);

    fn xp_ui_plan_create(width: u16, height: u16, budget: usize) -> Raw;
    fn xp_ui_plan_drop(plan: Raw);
    fn xp_ui_plan_ready(plan: Raw) -> bool;
    fn xp_font_files_begin(fonts: Raw) -> bool;
    fn xp_font_files_cancel(fonts: Raw);
    fn xp_font_screen_page_pixels(fonts: Raw, font: i32, text: *const c_char, styles: u8) -> bool;
    fn xp_font_screen_scan_pixels(fonts: Raw) -> bool;
    fn xp_font_screen_pin_resident(fonts: Raw) -> bool;
    fn xp_font_screen_end(fonts: Raw) -> bool;
    fn xp_font_screen_load_pixels(fonts: Raw, mode: u8, plan: Raw) -> u8;
    fn xp_crc32(data: *const u8, len: usize) -> u32;
    fn xp_epub_toolbar_font_identity(
        reader: Raw,
        scene: *const Scene,
        extra: *const i32,
        count: usize,
        identity: *mut u32,
    ) -> bool;
    fn xp_epub_toolbar_popup(reader: Raw) -> Raw;
    fn xp_epub_toolbar_visit_title(
        reader: Raw,
        context: Raw,
        visit: unsafe extern "C" fn(Raw, *const c_char) -> bool,
    ) -> bool;
    fn xp_epub_toolbar_spare(
        drawing: Raw,
        bytes: *mut usize,
        labels: *mut *const c_void,
    ) -> *mut u8;
    fn xp_epub_toolbar_text(labels: *const c_void, handle: u32) -> *const u8;
}

pub fn crc32(bytes: &[u8]) -> u32 {
    unsafe { xp_crc32(bytes.as_ptr(), bytes.len()) }
}

struct Plan(Raw);
impl Drop for Plan {
    fn drop(&mut self) {
        unsafe { xp_ui_plan_drop(self.0) }
    }
}
struct Metrics(bool);
impl Drop for Metrics {
    fn drop(&mut self) {
        if self.0 {
            unsafe { xp_font_files_cancel(ptr::null_mut()) }
        }
    }
}

struct World;
impl Ports for World {
    type Plan = Plan;
    type Metrics = Metrics;
    type Commands = Vec<scene::Command>;
    type Layers = Box<Option<Plan>>;

    fn action_font(&self) -> i32 {
        12
    }
    fn dialog_font(&self) -> i32 {
        14
    }
    fn metrics(&mut self) -> Metrics {
        let fonts = ptr::null_mut();
        let active = unsafe { xp_font_files_begin(fonts) };
        if active {
            unsafe { xp_font_screen_page_pixels(fonts, self.action_font(), c" ".as_ptr(), 1) };
        }
        Metrics(active)
    }
    fn plan(&mut self, budget: usize) -> Option<Plan> {
        let (mut width, mut height) = (0, 0);
        unsafe { p26_panel(&mut width, &mut height) };
        let plan = unsafe { xp_ui_plan_create(width, height, budget) };
        (!plan.is_null()).then_some(Plan(plan))
    }
    fn plan_ready(&mut self, plan: &Plan) -> bool {
        unsafe { xp_ui_plan_ready(plan.0) }
    }
    fn scan(&mut self) -> bool {
        unsafe { xp_font_screen_scan_pixels(ptr::null_mut()) }
    }
    fn pin(&mut self) -> bool {
        unsafe { xp_font_screen_pin_resident(ptr::null_mut()) }
    }
    fn end(&mut self) -> bool {
        unsafe { xp_font_screen_end(ptr::null_mut()) }
    }
    fn generation(&mut self) -> u32 {
        unsafe { p26_generation() }
    }
    fn load(&mut self, plan: Option<&mut Plan>) -> Pixels {
        const PIXELS_ONLY: u8 = 0;
        let plan = plan.map_or(ptr::null_mut(), |p| p.0);
        match unsafe { xp_font_screen_load_pixels(ptr::null_mut(), PIXELS_ONLY, plan) } {
            1 => Pixels::Resident,
            2 => Pixels::Reloaded,
            3 => Pixels::Bound,
            4 => Pixels::Degraded,
            _ => Pixels::Failed,
        }
    }
    fn degraded(&mut self) {
        unsafe { p26_degraded() }
    }
    fn actions(&mut self, _: &mut Plan, actions: &Actions) {
        unsafe { p26_scope(false) };
        for (message, progress) in actions.layers() {
            unsafe { p26_message(message) };
            if let Some(value) = progress {
                unsafe { p26_progress(message, value) };
            }
        }
        unsafe { p26_unscope() };
    }
    fn scene<R: Resources>(
        &mut self,
        plan: &mut Plan,
        commands: &[scene::Command],
        resources: &R,
    ) -> bool {
        unsafe extern "C" fn valid<R: Resources>(raw: Raw, handle: u32, generation: u32) -> bool {
            (*raw.cast::<R>()).valid(handle, generation)
        }
        unsafe extern "C" fn draw<R: Resources>(
            raw: Raw,
            _: Raw,
            command: *const scene::Command,
            _: scene::Rect,
            _: *const u8,
            _: usize,
        ) -> bool {
            match (*raw.cast::<R>()).resolve(&*command) {
                Some(Leaf::Icon) => p26_icon((*command).resource),
                Some(Leaf::Text(text)) => p26_text(command, text.as_ptr()),
                None => return false,
            }
            true
        }
        let recorder = Recorder {
            context: ptr::from_ref(resources).cast_mut().cast(),
            valid: valid::<R>,
            resource: draw::<R>,
            preview: ptr::null_mut(),
        };
        unsafe {
            p26_scope(true);
            let ready = p26_scene(plan.0, &Scene::new(commands), &recorder);
            p26_unscope();
            ready
        }
    }
    fn dialog(&mut self, _: &mut Plan, dialog: Ptr<c_void>, selection: i32) {
        unsafe {
            p26_scope(false);
            p26_dialog(dialog.get(), selection);
            p26_unscope();
        }
    }
    fn selection(&mut self, dialog: Ptr<c_void>) -> i32 {
        unsafe { p26_selection(dialog.get()) }
    }
    fn layers(&mut self) -> Option<Self::Layers> {
        unsafe { p26_layers() }.then(|| Box::new(None))
    }
    fn commands(&mut self, count: usize) -> Option<Self::Commands> {
        unsafe { p26_commands(count * size_of::<scene::Command>()) }
            .then(|| vec![Default::default(); count])
    }
    fn orientation(&mut self) -> u8 {
        unsafe { p26_orientation() }
    }
    fn font_identity(
        &mut self,
        reader: Ptr<c_void>,
        commands: &[scene::Command],
        extra: &[i32],
    ) -> Option<u32> {
        let mut identity = 0;
        let scene = Scene::new(commands);
        unsafe {
            xp_epub_toolbar_font_identity(
                reader.get(),
                &scene,
                extra.as_ptr(),
                extra.len(),
                &mut identity,
            )
        }
        .then_some(identity)
    }
    fn popup(&mut self, reader: Ptr<c_void>) -> Ptr<c_void> {
        Ptr::new(unsafe { xp_epub_toolbar_popup(reader.get()) })
    }
    fn borrow_pending(&mut self, source: &Source) -> bool {
        unsafe { p26_borrow(source) }
    }
    fn title(
        &mut self,
        reader: Ptr<c_void>,
        visit: impl FnOnce(&mut Self, Option<&CStr>) -> bool,
    ) -> bool {
        struct Visit<'a, F>(&'a mut World, Option<F>);
        unsafe extern "C" fn run<F: FnOnce(&mut World, Option<&CStr>) -> bool>(
            raw: Raw,
            text: *const c_char,
        ) -> bool {
            let visit = &mut *raw.cast::<Visit<'_, F>>();
            let title = (!text.is_null()).then(|| CStr::from_ptr(text));
            visit.1.take().unwrap()(visit.0, title)
        }
        fn thunk<F: FnOnce(&mut World, Option<&CStr>) -> bool>(
            _: &Visit<'_, F>,
        ) -> unsafe extern "C" fn(Raw, *const c_char) -> bool {
            run::<F>
        }
        let mut context = Visit(self, Some(visit));
        let run = thunk(&context);
        unsafe {
            xp_epub_toolbar_visit_title(reader.get(), ptr::from_mut(&mut context).cast(), run)
        }
    }
}

struct Live(*const c_void);
impl Resources for Live {
    fn valid(&self, handle: u32, generation: u32) -> bool {
        generation == 1
            && ((handles::CONTENTS..=handles::NEXT).contains(&handle)
                || unsafe { !xp_epub_toolbar_text(self.0, handle).is_null() })
    }
    fn resolve(&self, command: &scene::Command) -> Option<Leaf<'_>> {
        if command.kind == scene::Kind::Bitmap as u8 {
            return Some(Leaf::Icon);
        }
        let text = unsafe { xp_epub_toolbar_text(self.0, command.resource) };
        (!text.is_null()).then(|| Leaf::Text(unsafe { CStr::from_ptr(text.cast()) }))
    }
}

unsafe fn arena(scene: &Scene, drawing: Raw) -> (Arena, Live) {
    let (mut bytes, mut labels) = (0, ptr::null());
    let spare = xp_epub_toolbar_spare(drawing, &mut bytes, &mut labels);
    let arena = Arena {
        commands: scene.commands.cast_mut(),
        count: scene.command_count,
        end: spare.add(bytes),
    };
    (arena, Live(labels))
}

#[no_mangle]
unsafe extern "C" fn p26_rust_save(
    reader: Raw,
    scene: &Scene,
    drawing: Raw,
    actions: &Actions,
    dialog: Raw,
    image: u32,
) -> *mut Receipt {
    let (arena, live) = arena(scene, drawing);
    let request = Request {
        reader: Ptr::new(reader),
        actions: Some(actions),
        dialog: Ptr::new(dialog),
        replay: REPLAY,
    };
    let label = |handle| xp_epub_toolbar_text(live.0, handle);
    Receipt::save(&mut World, arena, label, request, image)
        .map_or(ptr::null_mut(), |item| item.as_ptr())
}

#[no_mangle]
unsafe extern "C" fn p26_rust_prepare(
    reader: Raw,
    scene: &Scene,
    drawing: Raw,
    actions: &Actions,
    dialog: Raw,
    budget: usize,
    staged: usize,
) -> *mut Receipt {
    let (arena, live) = arena(scene, drawing);
    let request = Request {
        reader: Ptr::new(reader),
        actions: Some(actions),
        dialog: Ptr::new(dialog),
        replay: REPLAY,
    };
    let label = |handle| xp_epub_toolbar_text(live.0, handle);
    prepare(
        &mut World,
        arena,
        &live,
        label,
        request,
        budget,
        staged,
        || p26_image(),
    )
    .map_or(ptr::null_mut(), |(_layers, item)| item.as_ptr())
}

#[no_mangle]
unsafe extern "C" fn p26_rust_replay(receipt: &Receipt, live: bool, budget: usize) -> bool {
    // The next toolbar asks who owns the receipt on the panel.
    assert_eq!(receipt.reader(), p26_space().add(16).cast_const().cast());
    match receipt.admit(&mut World, live) {
        Admission::Borrowed => return true,
        Admission::Expired => return false,
        Admission::Current => {}
    }
    let mut actions = Actions {
        messages: [ptr::null(); 2],
        progress: [0; 2],
    };
    let mut image = 0;
    let mut overlay = None;
    p26_page(&mut actions, &mut image)
        && receipt.record(&mut World, &mut overlay, Some(&actions), budget, image)
}

#[path = "driver.rs"]
mod driver;
