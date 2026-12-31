#![forbid(unsafe_code)]

use super::*;
use crate::app::files::tests::Card;
use xp_ui::model::{CONFIRM, LEFT, RIGHT};

#[test]
fn only_visible_sibling_images_are_considered_on_both_passes() {
    let card = Card::new(&[
        "/a/",
        "/a/.hidden.jpg",
        "/a/dir.bmp/",
        "/a/book.epub",
        "/a/a.PNG",
        "/a/b.bmp",
        "/a/c.jpg",
        "/a/d.JPEG",
    ]);
    let list = Siblings::scan(&card, b"/a/b.bmp").unwrap();
    let calls = card.take();
    assert_eq!(calls[0], "open /a");
    assert_eq!(calls.last().unwrap(), "close /a/");
    let rewind = calls.iter().position(|s| s == "rewind /a/").unwrap();
    assert_eq!(calls[1..rewind], calls[rewind + 1..calls.len() - 1]);
    assert_eq!(calls.iter().filter(|s| *s == "next 0").count(), 2);
    let state = list.select(b"/a/b.bmp");
    assert_eq!((state.selected, state.count), (1, 4));
    assert_eq!(list.select(b"/a/B.bmp").selected, -1);
    assert_eq!(list.get(-1), None);
    assert_eq!(list.get(4), None);
    assert_eq!(list.get(0), Some(b"a.PNG".as_slice()));
    assert_eq!(list.get(3), Some(b"d.JPEG".as_slice()));
    assert_eq!(split(b"x.bmp").0, b"/");
    assert_eq!(split(b"/x.bmp").0, b"/");
    assert_eq!(split(b"/a/x.bmp").0, b"/a");
    card.fail("open /a");
    assert!(Siblings::scan(&card, b"/a/b.bmp").is_none());
    assert_eq!(card.take(), ["open /a"]);
}

#[test]
fn scan_closes_on_refusal_and_rewinds_after_an_interrupted_count() {
    use crate::app::home_test_allocator::Probe;
    let card = Card::new(&["/a.bmp", "/b.jpg"]);
    let mut visit = Visit::launch(b"/b.jpg", true, || panic!()).unwrap();
    let probe = std::rc::Rc::new(Probe::new(core::alloc::Layout::new::<storage::Scratch>()));
    card.refuse_scratch.set(Some(probe.clone()));
    visit.enter(&card, false);
    assert_eq!(card.take(), ["open /", "close /"]);
    assert_eq!(visit.model.image.selected, -1);
    assert_eq!(visit.model.image.count, 0);
    assert_eq!(visit.model.image.can_set_cover, 1);
    card.interrupt.set(Some(1));
    visit.enter(&card, false);
    assert_eq!(visit.model.image.selected, 1);
    assert_eq!(visit.model.image.count, 2);
    assert_eq!(
        card.take(),
        [
            "open /",
            "next 0",
            "close /a.bmp",
            "next 1",
            "rewind /",
            "next 0",
            "close /a.bmp",
            "next 1",
            "close /b.jpg",
            "next 2",
            "close /"
        ]
    );
    assert_eq!(probe.counts(), (2, 1, 1, 0, 1));
}

fn release(model: &mut Model, button: u32) -> Action {
    model.input(
        &Input {
            released: button,
            ..Default::default()
        },
        true,
        || false,
    )
}

#[test]
fn committed_and_rejected_image_selection() {
    let mut m = Model::default();
    m.image.count = 3;
    m.image.can_set_cover = 1;
    m.retry.committed = 1;
    assert_eq!(release(&mut m, LEFT), Action::Stay);
    assert_eq!(
        release(&mut m, RIGHT),
        Action::Sibling {
            restore_on_failure: true
        }
    );
    assert_eq!(m.image.selected, 1);
    assert_eq!(boot::image_hints(&m.image), 7);
    m.retry.committed = 0;
    assert_eq!(
        release(&mut m, RIGHT),
        Action::Sibling {
            restore_on_failure: false
        }
    );
    assert_eq!(release(&mut m, RIGHT), Action::Stay);
    assert_eq!(release(&mut m, CONFIRM), Action::Confirm);
    m.retry.cover = 1;
    m.gate.reject_until_input();
    assert_eq!(m.input(&Input::default(), true, || panic!()), Action::Stay);
    assert_eq!(
        m.input(
            &Input {
                pressed: RIGHT,
                held: RIGHT,
                ..Default::default()
            },
            true,
            || panic!()
        ),
        Action::Repaint
    );
    m.gate.publish(true);
    assert_eq!(release(&mut m, RIGHT), Action::Stay);
    assert_eq!(m.retry.cover, 1);
    assert_eq!(release(&mut m, LEFT), Action::Save);
    assert_eq!(m.retry.cover, 0);
    m.retry.current = 1;
    m.retry.index = -1;
    assert_eq!(release(&mut m, CONFIRM), Action::Reload);
    m.gate.reject_until_input();
    assert_eq!(release(&mut m, BACK), Action::Back);
}

#[test]
fn refused_sibling_restores_previous_receipt_and_retries_only_on_release() {
    let card = Card::new(&["/a.bmp", "/b.png"]);
    let mut v = Visit::launch(b"/a.bmp", true, || panic!()).unwrap();
    v.enter(&card, false);
    v.commit_image();
    assert_eq!(v.hints, 5);
    card.take();
    assert_eq!(
        release(&mut v.model, RIGHT),
        Action::Sibling {
            restore_on_failure: true
        }
    );
    v.sibling(
        true,
        false,
        |v, old| {
            assert_eq!(old, Some((b"/a.bmp".as_slice(), 5)));
            assert_eq!(v.path.bytes(), b"/b.png");
            assert_eq!(v.model.image.can_set_cover, 0);
            v.model.retry.current = 1;
            true
        },
        |v| {
            assert_eq!(v.path.bytes(), b"/a.bmp");
            v.commit_image();
        },
    );
    assert_eq!(v.model.image.selected, 0);
    assert_eq!(v.model.image.can_set_cover, 1);
    assert_eq!(
        v.model.input(&Input::default(), true, || true),
        Action::Stay
    );
    assert_eq!(
        release(&mut v.model, BACK),
        Action::Sibling {
            restore_on_failure: true
        }
    );
    v.sibling(
        true,
        true,
        |v, _| {
            v.commit_image();
            true
        },
        |_| panic!(),
    );
    assert_eq!(v.path.bytes(), b"/b.png");
    assert_eq!(v.hints, 3);
    v.enter(&card, true);
    assert!(card.take().is_empty());
    assert_eq!(release(&mut v.model, BACK), Action::Back);
}

#[test]
fn admission_retries_only_the_band_visit_and_drops_the_failed_path() {
    use crate::app::home_test_allocator::Probe;
    let probe = Probe::new(core::alloc::Layout::new::<Visit>());
    probe.fail_after(1, 1);
    let mut released = false;
    let v = Visit::launch(b"/a.bmp", true, || released = true).unwrap();
    assert!(released);
    assert_eq!(v.path.bytes(), b"/a.bmp");
    drop(v);
    probe.fail_after(1, 2);
    assert!(Visit::launch(b"/a.bmp", true, || {}).is_none());
    probe.fail_after(1, 1);
    assert!(Visit::launch(b"/a.bmp", false, || panic!()).is_none());
    assert_eq!(probe.counts(), (5, 1, 1, 0, 4));
}

#[test]
fn cover_order_and_refusal_do_not_mix_storage_and_memory_errors() {
    use super::cover::{Cover, Error, Output};
    use core::ffi::CStr;
    use std::collections::VecDeque;
    #[derive(Default)]
    struct Sink {
        events: Vec<String>,
        errors: VecDeque<Error>,
    }
    impl Output for Sink {
        fn copy(&mut self, _: &[u8], dest: &CStr, temporary: &CStr) -> Result<(), Error> {
            assert_eq!(
                temporary.to_str().unwrap(),
                format!("{}.tmp", dest.to_str().unwrap())
            );
            self.events.push(format!("copy {}", dest.to_str().unwrap()));
            self.errors.pop_front().map_or(Ok(()), Err)
        }
        fn convert(&mut self, _: &[u8]) -> Result<(), Error> {
            self.events.push("convert".into());
            self.errors.pop_front().map_or(Ok(()), Err)
        }
        fn release_fonts(&mut self) {
            self.events.push("release".into());
        }
        fn invalidate(&mut self, dest: &CStr) {
            self.events
                .push(format!("invalidate {}", dest.to_str().unwrap()));
        }
        fn custom_mode(&mut self) {
            self.events.push("custom".into());
        }
        fn save_settings(&mut self) {
            self.events.push("save".into());
        }
    }
    let mut out = Sink::default();
    let save = |out: &mut Sink, path: &[u8], overlay, bands| {
        Cover::for_image(path, overlay)
            .unwrap()
            .write(path, bands, out)
    };
    assert_eq!(Cover::for_image(b"/image.png", false), None);
    assert_eq!(Cover::for_image(b"jpg", true), None);
    save(&mut out, b"/image.PNG", true, true).unwrap();
    assert_eq!(
        out.events,
        [
            "copy /sleep-overlay.png",
            "invalidate /sleep-overlay.png",
            "save"
        ]
    );
    out.events.clear();
    save(&mut out, b"/sleep.bmp", false, true).unwrap();
    assert_eq!(out.events, ["invalidate /sleep.bmp", "custom", "save"]);
    out.events.clear();
    out.errors.push_back(Error::Io);
    assert_eq!(save(&mut out, b"/input.BMP", true, true), Err(Error::Io));
    assert_eq!(out.events, ["copy /sleep-overlay.bmp"]);
    out.events.clear();
    out.errors.push_back(Error::Shortage);
    save(&mut out, b"/input.JPEG", true, true).unwrap();
    assert_eq!(
        out.events,
        [
            "convert",
            "release",
            "convert",
            "invalidate /sleep.bmp",
            "custom",
            "save"
        ]
    );
    out.events.clear();
    out.errors.extend([Error::Shortage; 3]);
    assert_eq!(
        save(&mut out, b"/input.jpg", false, true),
        Err(Error::Shortage)
    );
    assert_eq!(out.events, ["convert", "release", "convert"]);
    out.events.clear();
    assert_eq!(
        save(&mut out, b"/input.bmp", false, false),
        Err(Error::Shortage)
    );
    assert_eq!(out.events, ["copy /sleep.bmp"]);
}

#[test]
fn cover_dialog_returns_to_the_same_session_after_destroying_the_child() {
    use crate::app::{dialog_tests as fixture, ActivityResult, Owner, Session, Target};
    use std::{boxed::Box, cell::Cell, rc::Rc};
    #[derive(Default)]
    struct Parent {
        created: Cell<bool>,
        pushed: Cell<Option<Confirmation>>,
        confirmed: Cell<Option<bool>>,
        before: Cell<usize>,
    }
    struct Screen(Rc<Parent>);
    impl Session for Screen {
        fn facts(&self) -> abi::LegacyFacts {
            abi::LegacyFacts {
                kind: abi::BITMAP,
                reader: 0,
                remote_input: 0,
                prevent_sleep: 0,
                exclusive_storage: 0,
                skip_delay: 0,
                input_over_page: 0,
            }
        }
        fn enter(&self, _: &App) {}
        fn input(&self, app: &App, _: Input) {
            self.0.before.set(fixture::files_destroyed());
            self.0
                .pushed
                .set(Some(confirm(app, b"/pictures/cover.bmp", || {
                    self.0.created.set(true)
                })));
        }
        fn render(&self, _: &mut abi::RenderToken) -> bool {
            true
        }
        fn exit(&self) {}
        fn take_result(&self) -> ActivityResult {
            ActivityResult::Closed
        }
        fn returned(&self, app: &App, result: ActivityResult) {
            assert!(!fixture::files_locked());
            assert_eq!(fixture::files_destroyed(), self.0.before.get() + 1);
            assert_eq!(app.target_facts().unwrap().kind, abi::BITMAP);
            let ActivityResult::Dialog(Some(answer)) = result else {
                panic!()
            };
            self.0
                .confirmed
                .set(Some(matches!(answer, dialog::Result::Confirmed(_))));
        }
        fn failed_push(&self) {
            panic!()
        }
    }
    let _guard = fixture::APP_LOCK.lock().unwrap();
    let app = fixture::build_app();
    let parent = Rc::new(Parent::default());
    let session: Box<dyn Session> =
        crate::app::stable_owner::initialized(|| Screen(parent.clone())).unwrap();
    app.replace(Owner::Session(session.into()));
    for adoption in [false, true] {
        fixture::files_fail_dialog(adoption);
        app.activity_loop();
        assert_eq!(parent.created.take(), adoption);
        assert_eq!(
            parent.pushed.take(),
            Some(if adoption {
                Confirmation::Rejected
            } else {
                Confirmation::Unavailable
            })
        );
        assert_eq!(fixture::files_destroyed(), usize::from(adoption));
        assert_eq!(app.navigation.parent_count(), 0);
        assert_eq!(parent.confirmed.take(), None);
    }
    for cancel in [true, false] {
        app.activity_loop();
        assert!(parent.created.take());
        assert_eq!(parent.pushed.take(), Some(Confirmation::Pending));
        assert!(matches!(app.navigation.current(), Some(Target::Dialog(_))));
        fixture::files_confirmation(app, cancel);
        assert_eq!(parent.confirmed.take(), Some(!cancel));
        assert_eq!(app.navigation.parent_count(), 0);
    }
    fixture::drop_app();
    assert_eq!(Rc::strong_count(&parent), 1);
}

// BmpViewerActivity::ViewerUnderlay::submit and selectSibling at 790bd9e3f.
// An admission refusal emits no bytes. A completed loading popup needs a
// recovery transfer if a later progress popup is refused twice.
#[test]
fn refused_popup_transfers_only_admitted_steps_and_restores_if_needed() {
    use std::cell::RefCell;
    for rejected in [0, 20, 50] {
        for recover in [false, true] {
            let card = Card::new(&["/a.bmp", "/b.bmp"]);
            let mut v = Visit::launch(b"/a.bmp", true, || panic!()).unwrap();
            v.enter(&card, false);
            v.commit_image();
            card.take();
            assert_eq!(
                release(&mut v.model, RIGHT),
                Action::Sibling {
                    restore_on_failure: true
                }
            );
            let trace = RefCell::new(Vec::new());
            let mut status = Progress::default();
            v.sibling(
                true,
                false,
                |v, old| {
                    assert_eq!(old, Some((b"/a.bmp".as_slice(), 5)));
                    for step in [0, 20, 50] {
                        let file = if step == 50 {
                            Some(card.open(v.path.card_name()).unwrap())
                        } else {
                            None
                        };
                        let mut first = true;
                        let admitted = status.submit(
                            || {
                                if step == rejected && (first || !recover) {
                                    first = false;
                                    trace.borrow_mut().push(-1);
                                    return false;
                                }
                                trace.borrow_mut().push(step);
                                true
                            },
                            || trace.borrow_mut().push(-2),
                        );
                        drop(file);
                        if !admitted {
                            v.model.retry.current = 1;
                            assert!(!status.submit(|| panic!(), || panic!()));
                            return status.presented;
                        }
                    }
                    v.commit_image();
                    trace.borrow_mut().push(100);
                    true
                },
                |v| {
                    assert_eq!(v.path.bytes(), b"/a.bmp");
                    trace.borrow_mut().push(-3);
                    v.commit_image();
                },
            );
            let mut expected = Vec::new();
            for step in [0, 20, 50] {
                if step == rejected {
                    expected.extend([-1, -2]);
                    if !recover {
                        expected.push(-1);
                        if step != 0 {
                            expected.push(-3)
                        }
                        break;
                    }
                }
                expected.push(step);
            }
            if recover {
                expected.push(100);
            }
            assert_eq!(trace.into_inner(), expected);
            assert_eq!(v.path.bytes(), if recover { b"/b.bmp" } else { b"/a.bmp" });
            assert_eq!(v.model.image.selected, i32::from(recover));
            assert_eq!(v.model.retry.current, u8::from(!recover));
            assert_eq!(v.model.retry.committed, 1);
            let files = card.take();
            if recover || rejected == 50 {
                assert_eq!(files, ["open /b.bmp", "close /b.bmp"])
            } else {
                assert!(files.is_empty())
            }
        }
    }
}
