// Compile the shipping controller against synchronous memory-only service leaves.
use std::cell::{Cell, RefCell};
use xp_ui::{
    model::{Input, BACK, CONFIRM, TOUCH_RELEASED},
    runtime::SceneGate,
    updates::{state::*, Feedback},
};
#[path = "../../rust/crates/xp-ffi/src/app/updates/flow.rs"]
mod flow;
#[path = "../../rust/crates/xp-ffi/src/app/updates/model.rs"]
mod model;
const STR_FIRMWARE_UPDATE_PROMPT: u16 = 1;
const STR_FIRMWARE_WRONG_DEVICE: u16 = 2;
const STR_FIRMWARE_WRITE_FAILED: u16 = 3;
struct Text;
impl Text {
    fn bytes(&self) -> &[u8] {
        b"/firmware.bin"
    }
}
struct Lock(RefCell<model::Model>);
impl Lock {
    fn with<T>(&self, f: impl FnOnce(&mut model::Model) -> T) -> T {
        f(&mut self.0.borrow_mut())
    }
}
struct Screen {
    kind: Kind,
    model: Lock,
    path: Cell<Option<Text>>,
    size: Cell<u32>,
    case: &'static str,
}
impl Screen {
    fn frame(&self) {
        use xp_ui::{
            ffi::{Buffer, SceneView},
            scene::Rect,
            updates::{view, Layout, Services},
        };
        let s = self.model.with(|m| m.state);
        let mut l = Layout::default();
        l.list.list.screen = Rect {
            x: 0,
            y: 0,
            w: 528,
            h: 792,
        };
        l.list.list.area = l.list.list.screen;
        l.list.list.font = 10;
        l.list.help_font = 10;
        l.list.header_height = 36;
        l.list.top_padding = 12;
        l.list.side_padding = 16;
        l.list.spacing = 8;
        l.progress_height = 24;
        l.popup_padding = 16;
        l.popup_gap = 8;
        l.popup_side_margin = 20;
        l.selection_padding = 8;
        use std::ffi::{c_char, c_void};
        unsafe extern "C" fn width(_: *mut c_void, _: *const c_char, _: i32, _: u8) -> i32 {
            40
        }
        unsafe extern "C" fn line(_: *mut c_void, _: i32) -> i32 {
            24
        }
        unsafe extern "C" fn text(_: *mut c_void, _: u32) -> *const c_char {
            c"text".as_ptr()
        }
        unsafe extern "C" fn height(_: *mut c_void, _: u32, _: i32, _: i16, _: u8, _: u8) -> i16 {
            24
        }
        let io = Services {
            rows: xp_ui::settings::settings_ffi::Services {
                context: std::ptr::null_mut(),
                row: None,
                width: Some(width),
                height: None,
                line: Some(line),
                count: 0,
                reserved: 0,
            },
            context: std::ptr::null_mut(),
            text: Some(text),
            text_height: Some(height),
        };
        let mut f = Feedback::default();
        let mut cmd = [xp_ui::scene::Command::default(); 20];
        let buffer = Buffer {
            commands: cmd.as_mut_ptr(),
            command_capacity: cmd.len() as u16,
            hits: std::ptr::null_mut(),
            hit_capacity: 0,
        };
        // SAFETY: SceneView contains only raw pointers and integers.
        let mut scene: SceneView = unsafe { std::mem::zeroed() };
        // SAFETY: The callbacks above need no context. All outputs are
        // disjoint and live through this synchronous foreign call.
        let status =
            unsafe { xp_ui::updates::ffi::build(&s, &l, &io, &buffer, &mut f, &mut scene) };
        assert_eq!(status, 1);
        assert_eq!(scene.commands, cmd.as_ptr());
        let handle = cmd[..usize::from(scene.command_count)]
            .iter()
            .find(|c| c.resource >= 0x40000000 && c.resource < 0x80000000)
            .map_or(0, |c| c.resource);
        if !view::keeps_frame(&s) {
            assert!(self.model.with(|m| m.publish(&s, &f)))
        }
        println!(
            "frame {handle:x} {} {} {} {} {}",
            s.processed,
            s.total,
            scene.refresh,
            s.sleep() as u8,
            s.delay() as u8
        )
    }
    fn wait(&self) {
        println!("render.wait");
        self.frame()
    }
    fn request(&self, now: bool) {
        println!("render.request {}", now as u8);
        if now {
            self.frame()
        }
    }
    fn finish(&self) {
        println!("finish")
    }
    fn station(&self) {
        println!("wifi.mode 1")
    }
    fn wifi(&self) {
        println!("push WifiSelection")
    }
    fn picker(&self) {
        println!("push FileBrowser")
    }
    fn disconnect(&self) -> bool {
        println!("wifi.disconnect 0");
        true
    }
    fn silent_restart(&self) {
        println!("restart.silent")
    }
    fn restart(&self) {
        println!("restart.normal")
    }
    fn delay(&self, n: u32) {
        println!("delay {n}")
    }
    fn check(&self) -> u32 {
        println!("ota.check");
        match self.case {
            "ota-current" => 1,
            "ota-offline" => 2,
            _ => 0,
        }
    }
    fn newer(&self) -> bool {
        println!("ota.newer");
        true
    }
    fn sizes(&self) -> (u32, u32) {
        (0, 100)
    }
    fn validate(&self, p: &Text) -> Result<u32, u16> {
        assert_eq!(p.bytes(), b"/firmware.bin");
        println!("file.open FW /firmware.bin\nfile.size 200\nfile.close firmware\npartition.next\nfirmware.validate /firmware.bin 1000");
        Ok(200)
    }
    fn confirm(&self, id: u16, name: &[u8]) {
        assert_eq!(id, STR_FIRMWARE_UPDATE_PROMPT);
        println!(
            "confirm STR_FIRMWARE_UPDATE_PROMPT | {}\npush Confirmation",
            std::str::from_utf8(name).unwrap()
        )
    }
    fn error(&self, id: Option<u16>) {
        assert_eq!(id, Some(STR_FIRMWARE_WRITE_FAILED))
    }
    fn install_job(&self) -> u32 {
        println!("ota.install\nSIM network.get");
        self.transfer(false)
    }
    fn write_job(&self, _: &Text) -> u32 {
        println!(
            "firmware.flash /firmware.bin revalidate\nSIM partition.next reopen validate reopen"
        );
        self.transfer(true)
    }
    fn transfer(&self, sd: bool) -> u32 {
        let transport = std::array::from_fn::<_, 100, _>(|i| i as u8 ^ 0x5a);
        let mut partition = [0xff; 100];
        println!("SIM erase");
        let mut start = 0;
        for end in [0, 1, 2, 99, 100] {
            partition[start..end].copy_from_slice(&transport[start..end]);
            start = end;
            println!("SIM write {end}");
            if sd {
                println!("firmware.progress {end} 100")
            } else {
                println!("ota.progress {end}")
            }
            self.progress(end as u32, 100)
        }
        if self.case == "sd-failure" {
            return 15;
        }
        assert_eq!(transport, partition);
        println!("SIM verify boot");
        0
    }
    fn activate(&self, _: i32) {
        unreachable!()
    }
    fn retry(&self, _: i32) {
        unreachable!()
    }
    fn load_fonts(&self) {
        unreachable!()
    }
    fn haptic(&self) {
        unreachable!()
    }
    fn restore_fonts(&self) {
        unreachable!()
    }
    fn clear_cache(&self) -> bool {
        unreachable!()
    }
}
fn main() {
    for case in [
        "ota-current",
        "ota-offline",
        "ota-cancel",
        "ota-install",
        "sd-cancel",
        "sd-install",
        "sd-failure",
    ] {
        let kind = if case.starts_with("sd") {
            Kind::Sd
        } else {
            Kind::Ota
        };
        let model = Lock(RefCell::new(model::Model::default()));
        model.with(|m| m.state = State::new(kind as u8, 0));
        let s = Screen {
            kind,
            model,
            path: Cell::new(None),
            size: Cell::new(0),
            case,
        };
        println!(
            "CASE {case}\nenter {}",
            if kind == Kind::Sd {
                "SdFirmwareUpdate"
            } else {
                "OtaUpdate"
            }
        );
        s.start();
        let back = Input {
            pressed: BACK,
            ..Input::default()
        };
        if kind == Kind::Sd {
            s.picked(Some(Text));
            s.confirmed(case == "sd-cancel");
            if case == "sd-failure" {
                s.frame();
                s.dispatch(back, 0, 0)
            }
        } else {
            s.joined(true);
            s.frame();
            if matches!(case, "ota-cancel" | "ota-install") {
                s.dispatch(
                    Input {
                        released: if case == "ota-cancel" { BACK } else { CONFIRM },
                        ..Input::default()
                    },
                    0,
                    0,
                );
                s.dispatch(
                    Input {
                        now_ms: 42,
                        ..Input::default()
                    },
                    0,
                    0,
                )
            } else {
                s.dispatch(back, 0, 0)
            }
            if case != "ota-install" {
                println!("exit OtaUpdate");
                s.leave()
            }
        }
    }
    let mut m = model::Model::default();
    m.state = State::new(FONTS, 0);
    m.state.phase = font::FAMILIES;
    let mut stale = m.state;
    stale.phase = font::GROUPS;
    m.pending = (
        Effect {
            action: Action::FontActivate as u8,
            ..Default::default()
        },
        true,
    );
    m.reject(true);
    assert!(m.gate.failed() && !m.ready && !m.pending.1 && m.pending.0.action == 0);
    assert!(!m.publish(&stale, &Feedback::default()) && m.gate.failed());
    assert!(m.publish(&m.state.clone(), &Feedback::default()) && !m.gate.failed());

    // The download-all row occupies index zero. A tap on the second family
    // must reach row two even if navigation previously selected row zero.
    let mut feedback = Feedback::default();
    feedback.rows.first_row = xp_ui::scene::Rect {
        x: 0,
        y: 0,
        w: 100,
        h: 20,
    };
    feedback.rows.count = 4;
    feedback.rows.uniform = 1;
    feedback.list = m.state.list;
    let tap = Input {
        touch_flags: TOUCH_RELEASED,
        touch_x: 10,
        touch_y: 50,
        ..Input::default()
    };
    assert!(m.publish(&m.state.clone(), &feedback));
    assert!(m.update(tap, 4, 3, false));
    assert_eq!(m.state.list.selected, 2);
    assert_eq!(m.pending.0.action, Action::FontActivate as u8);
    assert_eq!(m.pending.0.value, 2);
    assert!(m.pending.1);
    m.reject(true);
    assert!(!m.update(tap, 4, 3, false));
    assert_eq!(m.pending.0.action, 0);
    // Check the two cache repaint orders and ensure rejected touches do not clear.
    for option in 0..2 {
        let mut m = model::Model::default();
        m.state = State::new(CACHE, 0);
        let mut feedback = Feedback::default();
        feedback.options[option] = xp_ui::scene::Rect {
            x: 0,
            y: 40,
            w: 100,
            h: 20,
        };
        assert!(m.publish(&m.state.clone(), &feedback));
        assert!(m.update(tap, 0, 0, false));
        let (effect, haptic) = m.pending;
        assert!(haptic);
        if option == 0 {
            assert_eq!((effect.action, effect.repaint), (Action::Finish as u8, 2));
        } else {
            assert_eq!((effect.action, effect.repaint), (Action::Clear as u8, 1));
        }
        m.reject(true);
        assert!(!m.update(tap, 0, 0, false));
        assert_eq!(m.pending.0.action, 0);
    }
}
