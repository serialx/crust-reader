#![allow(dead_code)]
extern crate self as xp_ui;
mod scene;
mod model {
    #[repr(C)]
    pub struct ListState {
        pub selected: i32,
    }
}
mod utility {
    pub const HEADER: u32 = 1000;
    pub const FOOTER: u32 = 1001;
    pub const QR: u32 = 1004;
}
mod app {
    use super::scene::{Command, Rect, Refresh, Scene};
    use core::{ffi::c_void, mem::MaybeUninit, ptr};
    mod abi {
        #[derive(Clone, Copy)]
        #[repr(C)]
        pub struct Text {
            pub data: *const u8,
            pub len: usize,
        }
    }
    const STR_DISPLAY_QR: u16 = 1;
    const STR_BACK: u16 = 2;
    struct Resources;
    impl Resources {
        fn translate(&self, id: u16) -> abi::Text {
            let label = match id {
                STR_DISPLAY_QR => c"Title",
                STR_BACK => c"Back",
                _ => unreachable!(),
            };
            abi::Text {
                data: label.as_ptr().cast(),
                len: label.to_bytes().len(),
            }
        }
    }
    struct App {
        resources: Resources,
    }
    fn app() -> Option<&'static App> {
        Some(&App {
            resources: Resources,
        })
    }
    #[repr(u8)]
    #[derive(Clone, Copy)]
    enum SimpleScreen {
        SettingsRoot = 1,
        NetworkModes = 2,
        Qr = 5,
        Message = 8,
        Crash = 10,
        Transfer = 18,
    }
    mod scene {
        pub(super) use super::*;
        pub mod list {
            use super::*;
            type Raw = *mut c_void;
            pub type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
            pub type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
        }
        #[repr(C)]
        pub struct View {
            commands: *const Command,
            text: *const u8,
            interactions: *const c_void,
            generation: u32,
            count: u16,
            rest: [u16; 3],
        }
        pub fn wire(scene: &Scene<'_>) -> View {
            View {
                commands: scene.commands.as_ptr(),
                text: ptr::null(),
                interactions: ptr::null(),
                generation: scene.generation,
                count: scene.commands.len() as u16,
                rest: [0; 3],
            }
        }
        extern "C" {
            pub fn xp_native_simple_band_prepare(
                kind: SimpleScreen,
                title: *const u8,
                len: usize,
                scene: &View,
                paint: &Paint,
                owner: *mut c_void,
            ) -> *mut c_void;
        }
    }
    #[repr(C)]
    struct Paint {
        context: *mut c_void,
        clear: Option<extern "C" fn()>,
        text: Option<extern "C" fn()>,
        resource_valid: Option<extern "C" fn(*mut c_void, u32, u32) -> u8>,
        resource: Option<extern "C" fn()>,
    }
    mod view {
        #[derive(Default)]
        pub struct Layout {
            pub screen: super::Rect,
            pub title_font: i32,
        }
    }
    struct Startup {
        layout: fn(&mut view::Layout),
    }
    static XP_STARTUP: Startup = Startup {
        layout: |l| {
            l.screen.w = 480;
            l.screen.h = 800;
            l.title_font = 17;
        },
    };
    #[repr(C)]
    struct StartupLabels(*const u8);
    impl StartupLabels {
        fn paint(&self) -> Paint {
            extern "C" fn valid(_: *mut c_void, id: u32, g: u32) -> u8 {
                u8::from(id == 1 && g == 1)
            }
            Paint {
                context: ptr::from_ref(self).cast_mut().cast(),
                clear: None,
                text: None,
                resource_valid: Some(valid),
                resource: None,
            }
        }
    }
    struct Report {
        commands: [Command; 2],
        labels: StartupLabels,
    }
    impl Report {
        fn allocate() -> Option<Self> {
            Some(Self {
                commands: Default::default(),
                labels: StartupLabels(ptr::null()),
            })
        }
        fn prepare(&mut self, _: &App, reason: *const u8) -> Option<()> {
            self.labels = StartupLabels(reason);
            Some(())
        }
    }
    fn build<'a>(
        _: &App,
        _: (),
        commands: &'a mut [Command],
        _: &StartupLabels,
    ) -> Option<Scene<'a>> {
        commands[0].kind = scene_kind::Clear as u8;
        commands[1].kind = scene_kind::TextHandle as u8;
        commands[1].resource = 1;
        commands[1].generation = 1;
        Some(Scene {
            commands,
            text: &[],
            interactions: &[],
            refresh: Refresh::None,
            generation: 1,
        })
    }
    use super::scene::Kind as scene_kind;
    #[path = "../replay.rs"]
    mod replay;
    use core::ffi::c_char;
    mod startup {
        pub(super) use super::replay;
    }
    #[repr(C)]
    struct Progress([u16; 12]);
    include!("labels.rs");
    #[path = "../transfer.rs"]
    mod transfer;
    #[no_mangle]
    unsafe extern "C" fn bind_transfer(
        slot: *mut [u64; 32],
        labels: *const Labels,
        commands: *const Command,
        used: usize,
    ) -> replay::Binding {
        transfer::record(slot, &*labels, core::slice::from_raw_parts(commands, used))
    }
    #[no_mangle]
    unsafe extern "C" fn bind_menu(
        commands: *mut Command,
        used: usize,
        spare: *mut Command,
        count: usize,
        network: *mut c_void,
        labels: *const [*const core::ffi::c_char; 6],
        out: *mut replay::Binding,
    ) -> bool {
        let Some(b) = replay::menu::record(commands, used, spare, count, network, *labels) else {
            return false;
        };
        out.write(b);
        true
    }
    #[no_mangle]
    unsafe extern "C" fn freeze_network(slot: *mut c_void, network: *mut c_void, commands: *const Command, count: usize, out: *mut c_void) -> bool {
        replay::menu::freeze_network(slot, network, core::slice::from_raw_parts(commands, count), out)
    }
    #[no_mangle]
    unsafe extern "C" fn bind_qr(
        slot: *mut c_void,
        commands: *const [Command; 4],
        payload: abi::Text,
    ) -> replay::Binding {
        replay::Binding::qr(slot, &*commands, payload)
    }
    #[no_mangle]
    unsafe extern "C" fn bind(slot: *mut c_void, text: *const u8) -> replay::Binding {
        if text.is_null() {
            return replay::Binding::crash(slot);
        }
        let b = replay::Binding::message(slot.cast());
        let mut commands = [Command::default(); 2];
        commands[1].rect.x = -3;
        commands[1].rect.y = 88;
        commands[1].style = 5;
        commands[1].text_start = 1;
        b.remember(&Scene {
            commands: &commands,
            text: core::ffi::CStr::from_ptr(text.cast()).to_bytes_with_nul(),
            interactions: &[],
            generation: 0,
            refresh: Refresh::Fast,
        });
        b
    }
}
