    // The activities around the records, and the screen that the renderer remembers.
    use crate::xp_ui::scene::{Command, Kind};
    use std::{ffi::c_void, ptr};
    type Raw = *mut c_void;

    thread_local! {
        pub static CURRENT: std::cell::Cell<*const c_void> = const { std::cell::Cell::new(ptr::null()) };
        pub static KEPT: std::cell::Cell<*mut c_void> = const { std::cell::Cell::new(ptr::null_mut()) };
        pub static KEYBOARD: std::cell::Cell<Option<ptr::NonNull<keyboard::Keyboard>>> = const { std::cell::Cell::new(None) };
    }
    pub fn publish(source: *const c_void) {
        CURRENT.set(source);
    }
    /// DetachedRows::adopt.
    #[repr(C)]
    pub struct Detached {
        pub flags: [bool; 2],
        pub owner: Raw,
        pub operations: *const presentation_source::Operations,
    }
    pub unsafe fn adopt(out: Raw, owner: Raw, operations: *const presentation_source::Operations) {
        let out = &mut *out.cast::<Detached>();
        assert!(out.operations.is_null());
        (out.owner, out.operations) = (owner, operations);
    }
    /// A picture depends on every command. A copy may number its handles again, and a
    /// replay may turn the text of a scene into a handle.
    pub fn ink(commands: &[Command]) -> u8 {
        let sum = commands.iter().fold(1u32, |sum, c| {
            let kind = if c.kind == Kind::Text as u8 { Kind::TextHandle as u8 } else { c.kind };
            [kind.into(), c.rect.x as u32, c.rect.y as u32, c.font as u32, c.style.into(), c.paint.into()]
                .into_iter()
                .fold(sum, |sum, v: u32| (sum ^ v).wrapping_mul(16777619))
        });
        (sum ^ sum >> 16) as u8 & 0x7f
    }

    #[no_mangle]
    unsafe extern "C" fn xp_native_simple_current(slot: *mut c_void) -> bool {
        !slot.is_null() && ptr::eq(CURRENT.get(), slot)
    }
    unsafe extern "C" fn mark(raw: Raw, visit: presentation_source::Use, context: Raw, out: Raw, again: bool) -> bool {
        /// The prefix of a screen owner.
        #[repr(C)]
        struct Head(Raw, usize, *const scene::kept::Operations);
        ((*(*raw.cast::<Head>()).2).rows)(raw.cast(), visit, context, out, again)
    }
    #[no_mangle]
    unsafe extern "C" fn xp_native_screen_mark() -> presentation_source::Replay {
        mark
    }
    #[no_mangle]
    unsafe extern "C" fn xp_native_screen_keep(next: *mut c_void) {
        assert!(KEPT.replace(next).is_null());
        event(if next.is_null() { "keep nothing" } else { "keep" });
        CURRENT.set(next);
    }
    #[no_mangle]
    unsafe extern "C" fn xp_native_screen_release(_: *const c_void) -> bool {
        unreachable!()
    }
    #[no_mangle]
    unsafe extern "C" fn xp_native_dialog_begin(slot: Raw, heading: *const u8, _: *const u8, _: u8, _: Raw) -> *const c_void {
        assert!(heading.is_null());
        event("forget");
        if !ptr::eq(CURRENT.get(), slot) {
            return CURRENT.get();
        }
        CURRENT.replace(ptr::null());
        ptr::null()
    }
    unsafe extern "C" fn page_band(raw: Raw, first: i32, _: i32) -> *const u8 {
        if first == 0 {
            event("page band");
        }
        raw.cast()
    }
    unsafe extern "C" fn page_release(_: Raw) {
        event("page released");
    }
    unsafe extern "C" fn page_prepare(_: Raw) -> bool {
        event("page prepared");
        true
    }
    unsafe extern "C" fn page_drop(_: Raw) {
        event("page dropped");
    }
    static PAGE: [u8; 99 * 80] = [0x5a; 99 * 80];
    static ONCE: presentation_source::Operations = presentation_source::Operations {
        band: page_band,
        release: page_release,
        prepare: None,
        release_pixels: None,
        scratch: None,
        bytes: None,
        all_prepared: true,
    };
    static AGAIN: presentation_source::Operations = presentation_source::Operations {
        prepare: Some(page_prepare),
        release_pixels: Some(page_drop),
        all_prepared: false,
        ..ONCE
    };
    /// Copy the parent `source`. Null refuses.
    unsafe fn parent(name: &str, source: *const c_void, out: Raw, repeat: bool) -> bool {
        event(format_args!("copy {name}{}", if repeat { " again" } else { "" }));
        if source.is_null() || *source.cast::<bool>() {
            return false;
        }
        adopt(out, PAGE.as_ptr().cast_mut().cast(), if repeat { &AGAIN } else { &ONCE });
        true
    }
    /// The settings list is always copied for repeated use.
    pub mod settings {
        pub mod painted {
            pub mod recorded {
                use crate::app::*;
                pub unsafe fn capture(source: *const c_void, out: Raw) -> bool {
                    parent("list", source, out, true)
                }
            }
        }
    }

    pub mod presentation_source;
    #[repr(u8)]
    #[derive(Clone, Copy)]
    pub enum SimpleScreen {
        Any,
    }
    pub struct Paint;
    impl Resources {
        pub unsafe fn translate(&self, id: u16) -> abi::Text {
            const TEXTS: [&core::ffi::CStr; 9] =
                [c"", c"Crash", c"Back", c"Select", c"Up", c"Down", c"Delete?", c"No", c"Yes"];
            abi::Text::from_bytes(TEXTS[usize::from(id)].to_bytes())
        }
        pub unsafe fn draw_text(&self, _: &Command, _: crate::xp_ui::scene::Rect, text: abi::Text) {
            event(format_args!("key {}", text.text()));
        }
    }

    /// The labels of an activity: heading, body and the two rows.
    pub mod dialog {
        use super::*;
        pub unsafe fn label(_: bool, owner: *const c_void, handle: u32) -> *const u8 {
            let labels = &*owner.cast::<[*const u8; 4]>();
            labels.get(handle.wrapping_sub(1) as usize).map_or(ptr::null(), |&label| label)
        }
        pub mod replay {
            use super::*;
            /// Build the question as the activity does.
            pub unsafe fn question<R>(
                _: &App,
                selected: u8,
                _: &[*const u8; 4],
                consume: impl FnOnce(&crate::xp_ui::scene::Scene<'_>) -> R,
            ) -> Option<R> {
                Some(consume(&crate::app::scene::shown_list::scene(&commands(true, selected))))
            }
        }
        /// Heading, body, two rows and the button hints.
        pub fn commands(clear: bool, selected: u8) -> [Command; 6] {
            let text = |resource: u32| Command {
                kind: Kind::TextHandle as u8,
                resource,
                generation: 1,
                rect: crate::xp_ui::scene::Rect { x: 8, y: 40 * resource as i16, w: 0, h: 0 },
                paint: u8::from(resource == 3 + u32::from(selected)),
                ..Command::default()
            };
            let first = Command {
                kind: if clear { Kind::Clear } else { Kind::Fill } as u8,
                ..Command::default()
            };
            let hints = Command { kind: Kind::Bitmap as u8, ..text(9) };
            [first, text(1), text(2), text(3), text(4), hints]
        }
    }
    mod percent {
        use super::{scene::list::leaves::Leaf, startup::replay::dialog::Hints, *};
        pub unsafe fn percent_leaf(owner: *const c_void, page: *const c_void, handle: u32) -> Option<Leaf> {
            assert!(!page.is_null());
            match handle {
                9 => Some(Hints::Steps.leaf()),
                handle => Leaf::label(dialog::label(false, owner, handle)),
            }
        }
        pub unsafe fn percent_page(reader: *mut c_void, out: *mut c_void, repeat: bool) -> bool {
            parent("page", reader, out, repeat)
        }
    }

    /// The surroundings of startup.rs. The report has a header, two texts and the hints.
    pub mod startup {
        use super::{scene::list::tests, *};
        use crate::xp_core::i18n::ids::*;
        use crate::xp_ui::scene::{Refresh, Scene};
        use std::mem::MaybeUninit;
        mod view {
            pub const HEADER: u32 = 2;
            pub const HINTS: u32 = 3;
            #[derive(Default)]
            pub struct Layout {
                pub screen: crate::xp_ui::scene::Rect,
                pub title_font: i32,
            }
        }
        struct Startup {
            layout: fn(&mut view::Layout),
            failed: fn() -> !,
        }
        static XP_STARTUP: Startup = Startup {
            layout: |l| (l.screen.w, l.screen.h, l.title_font) = (528, 792, 17),
            failed: || panic!("the screen cannot be shown"),
        };
        struct Labels {
            panic: *const u8,
        }
        struct Report {
            commands: [Command; 4],
            labels: Labels,
        }
        impl Report {
            fn allocate() -> Option<Box<Self>> {
                unsafe {
                    stable_owner::allocate(|p: *mut Self| {
                        p.write(Self { commands: Default::default(), labels: Labels { panic: ptr::null() } })
                    })
                }
            }
            fn prepare(&mut self, _: &App, reason: *const u8) -> Option<view::Layout> {
                self.labels.panic = reason;
                Some(view::Layout::default())
            }
        }
        fn build<'a>(_: &App, _: view::Layout, commands: &'a mut [Command; 4], _: &Labels) -> Option<Scene<'a>> {
            for (i, (c, kind)) in commands.iter_mut().zip([Kind::Clear, Kind::TextHandle, Kind::Bitmap, Kind::Bitmap]).enumerate() {
                *c = Command { kind: kind as u8, resource: i as u32, generation: 1, ..Command::default() };
            }
            Some(scene::shown_list::scene(commands))
        }
        unsafe extern "C" fn valid(_: *mut c_void, h: u32, generation: u32) -> u8 {
            (generation == 1 && (1..=3).contains(&h)).into()
        }
        unsafe fn text(labels: &Labels, _: u32) -> abi::Text {
            abi::Text::from_bytes(core::ffi::CStr::from_ptr(labels.panic.cast()).to_bytes())
        }
        pub mod replay;
        pub unsafe fn show_crash(storage: *mut c_void, reason: *const u8) {
            let app = &tests::APP;
            let mut report = Report::allocate().unwrap();
            let layout = report.prepare(app, reason).unwrap();
            let scene = build(app, layout, &mut report.commands, &report.labels).unwrap();
            replay::crash(&scene, &report.labels, storage);
        }
    }

    pub struct Navigation;
    pub enum Target {
        Keyboard(ptr::NonNull<keyboard::Keyboard>),
    }
    impl Navigation {
        pub fn current(&self) -> Option<Target> {
            KEYBOARD.get().map(Target::Keyboard)
        }
    }
    pub mod keyboard {
        use super::*;
        use crate::xp_ui::{
            keyboard::{owner::{KeyPainter, KeyboardImage, Keys, Resources}, PaintKey},
            scene::{Rect, Scene},
        };
        mod paint {
            use super::*;
            pub fn small_font() -> i32 {
                8
            }
            pub unsafe fn key(_: &abi::Resources, _: &Command, _: &PaintKey, _: u8, _: bool, _: bool) {
                event("key");
            }
        }
        fn xp_keyboard_layouts() {}
        fn metrics(_: &abi::Resources) {}
        unsafe fn chrome(_: &abi::Resources, _: *mut c_void, _: &Command, _: Rect, _: &[u8]) {
            unreachable!()
        }
        pub struct NativeMemory;
        pub struct Keyboard {
            pub object: ptr::NonNull<c_void>,
            pub typed: &'static [u8],
        }
        impl Keyboard {
            fn host(&self) -> &Self {
                self
            }
            fn last_image(&self) -> Option<Box<KeyboardImage<NativeMemory>>> {
                unsafe {
                    stable_owner::allocate(|p: *mut KeyboardImage<NativeMemory>| {
                        p.write(KeyboardImage { typed: self.typed, memory: NativeMemory })
                    })
                }
            }
        }
        struct Live;
        impl KeyPainter for Live {
            fn draw_chrome(&self, _: &Command, _: Rect, _: &[u8]) {}
            fn draw_key(&self, _: &Command, _: &PaintKey, _: u8, _: bool, _: bool) {
                event("key");
            }
            fn draw_text(&self, _: &Command, _: Rect, text: &[u8]) {
                event(format_args!("key {}", core::str::from_utf8(&text[..text.len() - 1]).unwrap()));
            }
        }
        mod replay;
        pub unsafe fn show(app: &'static App, keyboard: &Keyboard, refresh: impl FnOnce()) -> bool {
            let commands = crate::xp_ui::keyboard::owner::commands(keyboard.typed.len());
            let scene = Scene { text: keyboard.typed, ..scene::shown_list::scene(&commands) };
            let update = replay::show(app, &scene, b"Name\0", &mut Keys(&Live), keyboard.object.as_ptr());
            let shown = update.is_some();
            if shown {
                refresh();
            }
            shown
        }
    }
