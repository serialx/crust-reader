// SAFETY(unsafe_code): A screen owns the pinned Text visit on one thread. Model
// and render callbacks are synchronous. Drop revokes the popup before freeing it.
use crate::event;
use core::{
    cell::Cell,
    ffi::c_void,
    ptr::{self, NonNull},
};
use xp_ui::{
    model::{Input, CONFIRM, NAV_NEXT, NAV_PREVIOUS},
    reader_chrome::list::Theme,
    scene::Rect,
};
#[path = "../../../crates/xp-ffi/src/app/result.rs"]
mod result;
#[path = "../../../crates/xp-ffi/src/app/stable_owner.rs"]
mod stable_owner;
#[path = "../../../crates/xp-ffi/src/app/sync.rs"]
mod sync;
#[path = "../../../crates/xp-ffi/src/app/epub"]
mod epub {
    pub(super) mod children {
        // The test render lock is an inherent method, so Services goes unused.
        #[allow(unused_imports)]
        pub(in crate::app) mod text;
        use crate::app::commands;
    }
    pub(super) mod settings {
        // Metrics are constant. Leave the empty, terminated label intact.
        pub fn size_label(_: u8, _: &mut [u8; 7]) {}
    }
    pub(super) mod option_popup {
        pub mod text_settings {
            pub fn popup(
                _: &super::super::super::abi::Resources,
                _: *mut core::ffi::c_void,
                _: *mut u8,
            ) {
                unreachable!()
            }
        }
    }
}
use epub::children::text::Owner;
mod settings {
    // Bind the owner's unit-returning service to the actual fallible save.
    // native_save_binding pins this one-line connection in the app shell.
    pub fn save_edit() {
        crate::settings::save::save();
    }
}
pub(crate) mod abi {
    use super::*;
    #[derive(Clone, Copy)]
    #[repr(C)]
    pub struct Text {
        pub data: *const u8,
        pub len: usize,
    }
    pub type TextSink = unsafe extern "C" fn(*mut c_void, Text) -> u8;
    pub struct Runtime {
        pub model_lock: unsafe fn(),
        pub model_unlock: unsafe fn(),
        pub touch_feedback: unsafe fn(u8),
    }
    pub struct Font;
    impl Font {
        pub fn get(&self) -> *mut u8 {
            ptr::null_mut()
        }
    }
    pub struct Resources {
        pub language: fn() -> u8,
        pub font_owner: Font,
        pub refresh: fn(u8),
    }
    impl Resources {
        pub fn sleep_loading() {
            unreachable!()
        }
        pub fn translate(&self, _: u16) -> Text {
            Text::from_terminated(b"title\0")
        }
        pub fn text_width(&self, _: Text, _: i32, _: u8) -> i32 {
            24
        }
        pub fn wrapped_height(&self, _: Text, _: i32, _: i16, _: u8, _: u8) -> i16 {
            18
        }
        pub unsafe fn line_height(&self, _: i32) -> i32 {
            18
        }
    }
}
mod resources {
    pub struct Text(Vec<u8>);
    impl Text {
        pub fn copy(b: &[u8]) -> Result<Self, ()> {
            Ok(Self(b.to_vec()))
        }
        pub fn bytes(&self) -> &[u8] {
            &self.0
        }
        pub fn wire(&self) -> super::abi::Text {
            super::abi::Text::from_bytes(&self.0)
        }
    }
}
mod commands {
    use xp_ui::scene::Command;
    pub struct Commands(Vec<Command>);
    impl Commands {
        pub fn new(_: u16) -> Self {
            Self(vec![Command::default(); 128])
        }
        pub fn as_mut_slice(&mut self) -> &mut [Command] {
            &mut self.0
        }
        pub fn recover(&self, _: &super::abi::Resources) -> bool {
            true
        }
        pub fn grow(&self, _: &super::abi::Resources) -> bool {
            false
        }
        pub fn clear(&mut self) {
            self.0.clear()
        }
    }
}
mod header {
    pub fn reader(_: super::Rect, _: super::abi::Text, _: bool) {
        unreachable!()
    }
}
mod scene {
    pub fn paint(
        _: &super::abi::Resources,
        _: &xp_ui::ffi::SceneView,
        _: &xp_ui::ffi::Paint,
    ) -> u8 {
        (!super::REJECT.replace(false)) as u8
    }
}
#[derive(Clone, Copy)]
struct Drawing;
impl Drawing {
    fn sample_theme(
        &self,
        _: &abi::Resources,
        theme: &mut Theme,
        _: xp_ui::reader_chrome::runtime::ThemeMode,
    ) -> Result<(), ()> {
        let screen = Rect {
            x: 0,
            y: 0,
            w: 528,
            h: 792,
        };
        *theme = Theme {
            screen,
            safe: screen,
            header_height: 32,
            row_min: 28,
            tab_height: 34,
            ..Theme::default()
        };
        Ok(())
    }
}
type Choice = unsafe extern "C" fn(*mut c_void, i32);
type Label = unsafe extern "C" fn(*mut c_void, u32, abi::TextSink, *mut c_void) -> u8;
thread_local! {
    static REJECT: Cell<bool> = const { Cell::new(false) };
    static WAIT: Cell<*const Owner> = const { Cell::new(ptr::null()) };
    static POPUP: Cell<Option<(i32, Choice, *mut c_void)>> = const { Cell::new(None) };
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static LOCKED: Cell<bool> = const { Cell::new(false) };
}
struct Popup {
    changed: u8,
    consumed: u8,
}
struct Leaves {
    text_storage: unsafe fn(u8, *mut c_void, *mut c_void),
    popup_active: fn(*mut c_void) -> u8,
    popup_show:
        fn(*mut c_void, abi::Text, abi::Text, i32, i32, Label, *mut c_void, Choice, *mut c_void),
    fonts_ensure_loaded: fn(u32, *mut u8, *mut u8),
}
impl Leaves {
    fn popup_input(&self, _: NonNull<c_void>) -> Popup {
        assert!(POPUP.get().is_none());
        Popup {
            changed: 0,
            consumed: 0,
        }
    }
}
struct App {
    runtime: &'static abi::Runtime,
    resources: &'static abi::Resources,
    epub: Leaves,
    child_drawing: Option<Drawing>,
}
fn app() -> Option<&'static App> {
    static APP: App = App {
        runtime: &abi::Runtime {
            model_lock: || assert!(!LOCKED.replace(true)),
            model_unlock: || assert!(LOCKED.replace(false)),
            touch_feedback: |_| unreachable!(),
        },
        resources: &abi::Resources {
            language: || 0,
            font_owner: abi::Font,
            refresh: |_| {},
        },
        child_drawing: Some(Drawing),
        epub: Leaves {
            text_storage: storage,
            popup_active: |_| 0,
            popup_show: |_, _, _, n, _, _, _, choose, ctx| {
                assert!(POPUP.replace(Some((n, choose, ctx))).is_none())
            },
            fonts_ensure_loaded: |_, _, _| {},
        },
    };
    Some(&APP)
}
unsafe fn storage(op: u8, slot: *mut c_void, data: *mut c_void) {
    match op {
        0 => data.cast::<*mut c_void>().write(slot),
        1 => POPUP.set(None),
        3 => {
            let l = &mut *data.cast::<crust_app::settings_widgets::text_view::Layout>();
            l.bezel = l.theme.screen;
            l.preview_percent = 20;
        }
        5 => event("load"),
        _ => unreachable!(),
    }
}
fn request_update() {
    event("update")
}
struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        event("unlock")
    }
}
impl App {
    fn render_lock(&self) -> Guard {
        assert!(!LOCKED.get());
        let p = WAIT.take();
        if !p.is_null() {
            REJECT.set(true);
            // The pending paint runs while input is waiting to acquire the lock.
            assert!(!unsafe { (*p).render() });
            assert!(!REJECT.get(), "the visit must reach the painter");
        }
        Guard
    }
}
pub struct Screen(stable_owner::StableOwner<Owner>);
impl Screen {
    pub fn open(tab: u8) -> Self {
        assert!(!ACTIVE.replace(true));
        let owner = Owner::new(app().unwrap().runtime).unwrap();
        assert!(unsafe { owner.enter(tab) });
        Self(owner)
    }
    fn input(&self, pressed: u32, released: u32) {
        let frame = Input {
            pressed,
            released,
            ..Input::default()
        };
        assert!(!unsafe { self.0.input(frame) });
    }
    pub fn previous(&self) {
        self.input(NAV_PREVIOUS, 0);
        assert_eq!(crate::events(), ["update"]);
    }
    pub fn select(&self, row: i32) {
        for _ in 0..=row {
            self.input(NAV_NEXT, 0);
            assert_eq!(crate::events(), ["update"]);
        }
    }
    pub fn confirm(&self) {
        self.input(0, CONFIRM);
    }
    // As in TextRows.cpp, cancel releases the target without invoking it.
    pub fn choose(&self, count: i32, index: Option<i32>) {
        let (n, choose, ctx) = POPUP.take().unwrap();
        assert_eq!(n, count);
        if let Some(i) = index {
            assert!((0..n).contains(&i));
            unsafe { choose(ctx, i) }
        }
    }
    pub fn reject_during_wait(&self) {
        WAIT.set(self.0.pointer().as_ptr());
        self.confirm();
        assert!(WAIT.take().is_null());
    }
    pub fn repaint(&self) {
        assert!(unsafe { self.0.render() });
        // The neutral frame releases the gate's suppressed buttons.
        self.input(0, 0);
    }
}
impl Drop for Screen {
    fn drop(&mut self) {
        WAIT.set(ptr::null());
        unsafe { self.0.exit() };
        ACTIVE.set(false);
    }
}
