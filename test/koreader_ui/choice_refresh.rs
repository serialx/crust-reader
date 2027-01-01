// SAFETY(unsafe_code): The host callback borrows its Host only for the synchronous sync call.
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use xp_ui::app::{self, Application, Transition};
use xp_ui::koreader::{sync, Operation, Options, Phase, Services, State};
use xp_ui::model::{EffectKind, Input, BACK, CONFIRM, DOWN, LEFT, RIGHT, UP};

#[derive(Default)]
struct Model {
    state: State,
}
#[derive(Default)]
struct Locked(RefCell<Model>);
impl Locked {
    fn with<T>(&self, f: impl FnOnce(&mut Model) -> T) -> T {
        f(&mut self.0.borrow_mut())
    }
}

#[derive(Default)]
struct Host {
    model: Locked,
    pending: Cell<bool>,
    frames: RefCell<Vec<(u8, u8)>>,
    comparison: u32,
}
impl Host {
    fn paint(&self) {
        self.model.with(|m| {
            self.frames
                .borrow_mut()
                .push((m.state.phase, m.state.selected))
        });
    }
    // Let the renderer take an immediate notification before the activity
    // task continues. Two requests in one loop tick must still yield one choice.
    fn request(&self, immediate: bool) {
        if immediate {
            self.paint();
        } else {
            self.pending.set(true);
        }
    }
    fn flush(&self) {
        if self.pending.take() {
            self.paint();
        }
    }
}

unsafe extern "C" fn service(raw: *mut c_void, op: Operation, a: u32, b: u32) -> u32 {
    // SAFETY: deliver_result supplies its own live, shared Host for this call.
    let owner = unsafe { &*raw.cast::<Host>() };
    let app = owner;
    use Operation::*;
    match op {
        HashPrimary | LoadBook => return 1,
        FetchPrimary => return 0,
        Publish => owner
            .model
            .with(|m| m.state.publish(a as u8, (b >> 16) as u8)),
        // REPAINT
        _ => unreachable!(),
    }
    0
}

struct Screen;
impl app::Activity for Screen {
    type Target = ();
    fn target(&self) {}
    fn is_reader(&self) -> bool {
        false
    }
}
impl app::Services<Screen> for Host {
    type RenderGuard = ();
    type Result = ();
    fn render_lock(&self) {}
    fn before_screen_change(&self, _: bool) -> bool {
        true
    }
    fn publish(&self, _: Option<()>, _: u32) {}
    fn clear_header(&self) {}
    fn enter(&self, _: ()) {}
    fn exit(&self, _: ()) {}
    fn with_result(&self, _: (), consume: impl FnOnce(())) {
        consume(())
    }
    fn deliver_result(&self, _: (), _: ()) {
        sync(
            Options::default(),
            &Services {
                context: std::ptr::from_ref(self).cast_mut().cast(),
                call: Some(service),
            },
            || unreachable!(),
            |_| (self.comparison, ()),
            |_| unreachable!(),
        );
    }
    fn request_update(&self) {
        self.request(false);
    }
    fn home(&self, _: bool) -> Option<Screen> {
        None
    }
    fn missing_pop(&self) {
        unreachable!()
    }
    fn stack_allocation_failed(&self) {
        unreachable!()
    }
    fn prepare_sleep(&self, _: ()) {
        unreachable!()
    }
}

fn main() {
    for (comparison, selected) in [(0, 1), (2, 0)] {
        for button in [DOWN, UP, LEFT, RIGHT, BACK, CONFIRM] {
            let host = Host {
                comparison,
                ..Host::default()
            };
            let app = Application::new();
            app.replace(Screen, &host);
            app.queue(Transition::Push(Screen));
            app.drain(&host);
            host.flush();
            host.frames.borrow_mut().clear();
            app.queue(Transition::Pop);
            app.drain(&host);
            host.flush();

            let choice = Phase::Result as u8;
            let mut expected = vec![(Phase::Syncing as u8, 0), (choice, selected)];
            assert_eq!(
                *host.frames.borrow(),
                expected,
                "extra unchanged choice repaint on Wi-Fi return before button {button}"
            );
            for (pressed, released) in [(button, 0), (0, button)] {
                let effect = host.model.with(|m| {
                    m.state.update(&Input {
                        pressed,
                        released,
                        ..Input::default()
                    })
                });
                if effect.invalidate != 0 {
                    host.request(false);
                }
                host.flush();
                match released {
                    0 => (),
                    BACK => assert_eq!(effect.kind, EffectKind::Cancel as u8),
                    CONFIRM => {
                        assert_eq!(effect.kind, EffectKind::Activate as u8);
                        assert_eq!(effect.value, i32::from(selected));
                    }
                    _ => expected.push((choice, selected ^ 1)),
                }
                assert_eq!(
                    *host.frames.borrow(),
                    expected,
                    "press {pressed}, release {released}"
                );
            }
        }
    }
}
