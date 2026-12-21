// Included inside the production owner in the build directory only.
use alloc::boxed::Box;
use xp_ui::ffi::{Paint, SceneView};
use xp_ui::reader_chrome::{list::Theme, runtime::ThemeMode};
extern "C" {
    fn update();
    fn lock_acquired();
    fn unlock();
    fn feedback(long: u8);
    fn refresh(mode: u8);
    fn on_paint();
    fn storage(op: u8, slot: *mut c_void, data: *mut c_void);
    fn reserve(domain: u8, size: usize) -> *mut u8;
    fn release(domain: u8, ptr: *mut u8);
    fn popup(
        _: *mut c_void,
        _: abi::Text,
        _: abi::Text,
        _: u32,
        _: i32,
        _: unsafe extern "C" fn(*mut c_void, u32, abi::TextSink, *mut c_void) -> u8,
        _: *mut c_void,
        _: unsafe extern "C" fn(*mut c_void, i32),
        _: *mut c_void,
    );
}
mod fixture_fonts {
    pub struct Family;
    pub fn catalog(_: *const ()) -> Family {
        Family
    }
    impl Family {
        pub fn families(&self) -> &[Family] {
            &[Family]
        }
        pub fn name(&self) -> &core::ffi::CStr {
            c"Sample"
        }
    }
    pub fn selectable(_: *const (), _: &[u8]) -> ([u32; 8], usize) {
        ([(1 << 14) | (1 << 18), 0, 0, 0, 0, 0, 0, 0], 2)
    }
}
struct Fixture {
    runtime: &'static abi::Runtime,
    resources: &'static abi::Resources,
    child_drawing: Option<Drawing>,
    epub: Leaves,
}
struct Lock;
impl Drop for Lock {
    fn drop(&mut self) {
        unsafe { unlock() }
    }
}
impl Fixture {
    fn render_lock(&self) -> Lock {
        unsafe { lock_acquired() };
        Lock
    }
}
struct Leaves {
    text_storage: unsafe extern "C" fn(u8, *mut c_void, *mut c_void),
    popup_active: fn(*mut c_void) -> u8,
    popup_show: unsafe extern "C" fn(
        *mut c_void,
        abi::Text,
        abi::Text,
        u32,
        i32,
        unsafe extern "C" fn(*mut c_void, u32, abi::TextSink, *mut c_void) -> u8,
        *mut c_void,
        unsafe extern "C" fn(*mut c_void, i32),
        *mut c_void,
    ),
}
struct Popup {
    changed: u8,
    consumed: u8,
}
impl Leaves {
    fn popup_input(&self, _: NonNull<c_void>) -> Popup {
        Popup {
            changed: 0,
            consumed: 0,
        }
    }
}
mod text_settings {
    pub fn popup(_: &super::abi::Resources, _: *mut super::c_void, _: *const super::c_void) {
        unreachable!()
    }
}
#[derive(Clone, Copy)]
struct Drawing;
impl Drawing {
    fn sample_theme(self, _: &abi::Resources, _: &mut Theme, _: ThemeMode) -> Result<(), ()> {
        Ok(())
    }
}
unsafe fn draw_header(rect: xp_ui::scene::Rect, title: abi::Text, list: bool) {
    assert!(list);
    assert_eq!((rect.x, rect.y, rect.w, rect.h), (0, 4, 528, 40));
    assert_eq!(
        core::slice::from_raw_parts(title.data, title.len),
        b"Text Settings"
    );
}
unsafe fn paint_frame(_: &abi::Resources, view: &SceneView, paint: &Paint) -> u8 {
    assert!(view.command_count >= 2);
    let header = &*view.commands.add(1);
    assert_eq!(header.resource, xp_ui::reader_chrome::list::HEADER);
    (paint.resource.unwrap())(paint.context, ptr::null(), header, header.rect);
    on_paint();
    1
}

fn app() -> &'static Fixture {
    static mut INSTANCE: *const Fixture = ptr::null();
    unsafe extern "C" fn noop() {}
    unsafe extern "C" fn translate(id: u16) -> abi::Text {
        abi::Text::from_bytes(CStr::from_ptr(xp_core::i18n::get(0, id)).to_bytes())
    }
    unsafe extern "C" fn width(_: abi::Text, _: i32, _: u8) -> i32 {
        64
    }
    unsafe extern "C" fn line(_: i32) -> i32 {
        20
    }
    unsafe {
        if INSTANCE.is_null() {
            let mut rt = app::test_resources::runtime();
            rt.model_lock = noop;
            rt.model_unlock = noop;
            rt.touch_feedback = feedback;
            let mut r = app::test_resources::resources();
            r.buffer_allocate = reserve;
            r.buffer_release = release;
            r.translate = translate;
            r.refresh = refresh;
            r.text_width = width;
            r.line_height = line;
            INSTANCE = Box::into_raw(Box::new(Fixture {
                runtime: Box::leak(Box::new(rt)),
                resources: Box::leak(Box::new(r)),
                child_drawing: Some(Drawing),
                epub: Leaves {
                    text_storage: storage,
                    popup_active: |_| 0,
                    popup_show: popup,
                },
            }));
        }
        &*INSTANCE
    }
}
#[no_mangle]
unsafe extern "C" fn inspect(owner: &Owner, out: *mut State, hits: *mut Hits) -> bool {
    owner.model.with(|m| {
        out.write(m.state);
        hits.write(m.hits);
        m.ready
    })
}
#[no_mangle]
unsafe extern "C" fn activate(owner: &Owner, row: i32) {
    owner.activate(row);
}
#[no_mangle]
unsafe extern "C" fn reject(owner: &Owner, failed: bool) {
    owner.model.with(|m| {
        if failed {
            m.gate.reject();
        } else {
            m.gate = SceneGate::default();
        }
    });
}
#[no_mangle]
unsafe extern "C" fn populate(owner: &Owner, count: u16, ring: i32) {
    let names = &mut *owner.families.get();
    names.resize_with(usize::from(count), || Text::copy(b"Missing").unwrap());
    let sizes = &mut *owner.sizes.get();
    sizes.resize_with(usize::from(count), || Size {
        points: 20,
        label: *b"20 pt\0\0",
    });
    owner.model.with(|m| {
        m.state.font_count = count;
        m.state.size_count = count;
        m.state.tabs[m.state.tab as usize].selected = ring;
    });
}

const _: () = assert!(
    size_of::<Owner>() <= 576 * size_of::<usize>() && align_of::<Owner>() <= align_of::<usize>()
);

#[no_mangle]
unsafe extern "C" fn fixture_text_enter(slot: *mut Owner, tab: u8) -> bool {
    Owner::initialize(slot, app().runtime);
    assert!(!(*slot).render());
    let ready = (*slot).enter(tab);
    if ready {
        update();
    }
    ready
}
#[no_mangle]
unsafe extern "C" fn fixture_text_input(owner: &Owner, input: &Input) -> bool {
    owner.input(*input)
}
#[no_mangle]
unsafe extern "C" fn fixture_text_render(owner: &Owner) {
    owner.render();
}
#[no_mangle]
unsafe extern "C" fn fixture_text_release(owner: *mut Owner) {
    (*owner).exit();
    ptr::drop_in_place(owner);
}
