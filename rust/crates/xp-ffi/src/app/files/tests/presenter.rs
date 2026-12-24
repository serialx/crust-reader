use super::super::presentation::Chrome;
use super::*;
use crate::app::row_presenter::{self, Frozen, Lock, Model, Prepared};
use std::sync::{Barrier, Mutex};
use xp_ui::{
    ffi::{Buffer, SceneView},
    home::{file_view, list_ffi, rows::Row},
    scene::{Arena, Interaction, Kind, Refresh},
};

impl Chrome for Fonts {
    fn icons(&self) -> bool {
        false
    }
    fn extensions(&self) -> bool {
        true
    }
    fn label(&self, h: u32) -> Option<&[u8]> {
        match h {
            file_view::HEADER_ROOT => Some(b"SD card"),
            file_view::HEADER_PICKER => Some(b"Select firmware"),
            file_view::EMPTY => Some(b"No files"),
            file_view::NO_BIN => Some(b"No bin"),
            _ => None,
        }
    }
    fn footer(&self, home: bool, rows: bool, select: bool) -> [&[u8]; 4] {
        [
            if home { b"Home" } else { b"Back" },
            if !rows {
                b""
            } else if select {
                b"Select"
            } else {
                b"Open"
            },
            if rows { b"Up" } else { b"" },
            if rows { b"Down" } else { b"" },
        ]
    }
    fn icon(&self, _: &[u8]) -> Option<&[u8]> {
        Some(b"book")
    }
}

fn directory(n: usize, len: usize) -> (Rc<Card>, Box<Visit>) {
    let card = Card::new(&[]);
    for i in 0..n {
        card.tree
            .borrow_mut()
            .insert(format!("/{i:02}{}.txt", "x".repeat(len - 6)));
    }
    let visit = enter(&card, Launch::Books(b"/"));
    card.take();
    (card, visit)
}

// Same entry point as xp_ui_file_view, with an independent XpUiHomeRows
// table. Fixture entries are numbered .txt files with 16-pixel icons.
fn native(visit: &Visit, l: Layout) -> (Vec<Command>, hits::Layout) {
    use core::ffi::c_void;
    unsafe extern "C" fn window(_: *mut c_void, _: u16, n: u16) -> u8 {
        u8::from(n <= 24)
    }
    unsafe extern "C" fn row(_: *mut c_void, i: u16, out: *mut Row) -> u8 {
        let h = 4 * u32::from(i) + 1;
        unsafe {
            out.write(Row {
                label: h,
                value: h + 1,
                icon: h + 3,
                icon_size: 16,
                ..Row::default()
            })
        }
        1
    }
    unsafe extern "C" fn width(_: *mut c_void, _: u32, _: i32, _: u8) -> i32 {
        28
    }
    unsafe extern "C" fn height(_: *mut c_void, _: u32, _: i32, _: u8, _: u8, _: i16) -> i32 {
        32
    }
    unsafe extern "C" fn line(_: *mut c_void, _: i32) -> i32 {
        16
    }
    let rows = list_ffi::Rows {
        context: core::ptr::null_mut(),
        window: Some(window),
        row: Some(row),
        width: Some(width),
        height: Some(height),
        line: Some(line),
        path: b"/".as_ptr(),
        path_len: 1,
        position: None,
    };
    let mut expected = vec![Command::default(); 128];
    let buffer = Buffer {
        commands: expected.as_mut_ptr(),
        hits: core::ptr::null_mut(),
        command_capacity: 128,
        hit_capacity: 0,
    };
    let mut scene = core::mem::MaybeUninit::<SceneView>::uninit();
    let mut hits = hits::Layout::default();
    let mut feedback = Feedback::default();
    // Every callback writes only its out parameter. The buffers are disjoint
    // and live for this call, which writes scene only on status 1.
    let status = unsafe {
        list_ffi::file_view(
            &visit.model.state,
            &visit.facts(),
            &l,
            &rows,
            &buffer,
            &mut feedback,
            &mut hits,
            scene.as_mut_ptr(),
        )
    };
    assert_eq!(status, 1);
    expected.truncate(unsafe { scene.assume_init() }.command_count as usize);
    (expected, hits)
}

#[derive(Default)]
struct Measured {
    chrome: Fonts,
    heights: usize,
    warmed: usize,
    generation: u32,
    measure_path: bool,
}
impl Metrics for Measured {
    fn generation(&self) -> Option<u32> {
        Some(self.generation)
    }
    fn split(&mut self, v: View<'_>, h: u32, _: i32, _: u8, _: i16) -> Option<(u16, u16)> {
        let name = v.get(h as usize / 4)?;
        Cuts::split(name, &name[..2], "xxx…".as_bytes())
    }
    fn prewarm(&mut self, v: View<'_>, first: usize, count: usize) {
        self.warmed += 1;
        assert!(v.get(first + count).is_none());
        let mut buf = [0; 512];
        for i in first..first + count {
            assert!(v.label(i, true, &mut buf).is_some());
            assert_eq!(self.icon_width(v.get(i).unwrap()), 16);
        }
    }
    fn chrome(&self) -> &dyn Chrome {
        &self.chrome
    }
    fn icon_width(&self, _: &[u8]) -> i16 {
        16
    }
    fn width(&mut self, view: View<'_>, h: u32, _: i32, _: u8) -> Result<i32, Error> {
        if self.measure_path {
            if h == file_view::ELLIPSIS {
                return Ok(3);
            }
            if h >= file_view::PATH_SUFFIX {
                let suffix = &view.path[(h - file_view::PATH_SUFFIX) as usize..];
                assert!(core::str::from_utf8(suffix).is_ok());
                return Ok(suffix.len() as i32);
            }
        }
        Ok(28)
    }
    fn height(&mut self, _: View<'_>, _: u32, _: i32, _: u8, _: u8, _: i16) -> Result<i32, Error> {
        self.heights += 1;
        Ok(32)
    }
    fn line(&mut self, _: i32) -> Result<i32, Error> {
        Ok(16)
    }
}

#[test]
fn native_commands_hits_cut_encoding_and_prewarm() {
    for (n, len) in [
        (0, 120),
        (1, 120),
        (12, 120),
        (23, 120),
        (24, 162),
        (24, 163),
        (25, 162),
        (25, 163),
        (60, 120),
    ] {
        let (_, mut visit) = directory(n, len);
        let mut l = layout();
        l.theme.safe.h = 1600;
        l.theme.screen.h = 1600;
        let (mut expected, hits) = native(&visit, l);
        let mut metrics = Measured {
            generation: 0xabcd1234,
            ..Measured::default()
        };
        visit
            .render(l, &mut metrics, |v, commands, _| {
                assert_eq!(commands, expected);
                assert!(v.get(24).is_none());
                Some(1)
            })
            .unwrap();
        let published = visit.model.hits().unwrap();
        assert_eq!(published.count, hits.count);
        for i in 0..=24 {
            assert_eq!(published.row(i), hits.row(i))
        }
        if n != 0 {
            // RowCuts::save stores the font generation in Clear and uses
            // the first twelve same-face measurements, high bit = ellipsis.
            expected[0].text_start = 0x1234;
            expected[0].text_len = 0xabcd;
            for c in expected.iter_mut().filter(|c| {
                c.kind == Kind::TextHandle as u8 && c.resource < 48 && c.resource % 4 == 1
            }) {
                c.text_start = 2;
                c.text_len = 0x8003;
                c.width = 32;
            }
        }
        assert_eq!(&visit.commands[..expected.len()], expected);
        metrics.heights = 0;
        // The physical recorder receives these same cuts before its synchronous loan.
        let mut next = Screen::new(|_: View<'_>, commands: &[Command], _: &Feedback| {
            assert_eq!(commands, expected);
            Some(2)
        });
        next.encoded = true;
        next.live = Some(1);
        visit.paint(l, &mut metrics, &mut next).unwrap();
        if n <= 12 {
            assert_eq!(metrics.heights, 0)
        }
        assert_eq!(metrics.warmed, usize::from(n != 0));
        metrics.generation += 1;
        metrics.heights = 0;
        let mut new_font = Screen::new(|_: View<'_>, _: &[Command], _: &Feedback| Some(3));
        new_font.live = Some(2);
        visit.paint(l, &mut metrics, &mut new_font).unwrap();
        assert_eq!(metrics.heights > 0, n != 0);
    }
}

#[test]
fn navigation_exact_byte_limit_one_rescan_and_changed_name() {
    // 24-byte descriptor, 24 four-byte offsets, 24 NUL-terminated names.
    for len in [162, 163] {
        let (card, mut visit) = directory(25, len);
        let mut l = layout();
        l.theme.screen.h = 1600;
        l.theme.safe.h = 1600;
        let mut fonts = Fonts::default();
        visit
            .render(l, &mut fonts, |v, _, _| {
                assert!(v.get(23).is_some());
                assert!(v.get(24).is_none());
                Some(7)
            })
            .unwrap();
        let mut nav = None;
        visit.exit(|_| true, |r| nav = Some(r));
        drop(visit);
        let mut nav = nav.unwrap();
        assert!(!nav.replay(
            &card,
            &mut { l },
            &mut fonts,
            |_| false,
            |_, _, _, _| panic!()
        ));
        assert!(card.take().is_empty());
        assert!(nav.replay(
            &card,
            &mut { l },
            &mut fonts,
            |k| k.source == 7,
            |_, v, _, _| v.get(24).is_none()
        ));
        assert_eq!(card.take().is_empty(), len == 162);
        nav.finish_loading();
        card.tree.borrow_mut().insert("/00-changed.txt".into());
        assert!(!nav.replay(
            &card,
            &mut { l },
            &mut fonts,
            |_| true,
            |_, _, _, _| panic!()
        ));
        assert_eq!(card.take().iter().filter(|s| *s == "open /").count(), 1);
    }
}

#[test]
fn kept_list_survives_a_font_load_and_other_saved_cuts() {
    let (card, mut visit) = directory(25, 120);
    let mut l = layout();
    l.theme.screen.h = 1600;
    l.theme.safe.h = 1600;
    let mut metrics = Measured {
        generation: 6,
        ..Measured::default()
    };
    visit.render(l, &mut metrics, |_, _, _| Some(1)).unwrap();
    // Following the selection measures row 0 too, so one shown row gets no saved cut.
    metrics.generation = 7;
    visit.model.state.list.selected = 24;
    visit.model.state.list.follow = 1;
    let mut count = 0;
    let mut screen = Screen::new(|_: View<'_>, commands: &[Command], _: &Feedback| {
        count = commands.len();
        Some(2)
    });
    screen.live = Some(1);
    visit.paint(l, &mut metrics, &mut screen).unwrap();
    let shown = visit.commands[..count].to_vec();
    assert_eq!(shown[0].text_start, 7);
    let mut nav = None;
    visit.exit(|_| true, |r| nav = Some(r));
    let mut nav = nav.unwrap();
    // An SD font loads its glyphs again for each picture.
    metrics.generation = 0x10008;
    let mut rebuilt = Vec::new();
    assert!(nav.replay(
        &card,
        &mut { l },
        &mut metrics,
        |_| true,
        |_, _, commands, _| {
            rebuilt = commands.to_vec();
            true
        }
    ));
    assert_eq!((rebuilt[0].text_start, rebuilt[0].text_len), (8, 1));
    let cuts = |commands: &[Command]| -> Vec<_> {
        let rows = commands.iter().filter(|c| c.max_lines == 2);
        rows.map(|c| c.text_start != 0).collect()
    };
    assert_ne!(cuts(&shown), cuts(&rebuilt));
    // The names still count.
    nav.finish_loading();
    let last = card.tree.borrow().iter().next_back().unwrap().clone();
    card.tree.borrow_mut().remove(&last);
    card.tree.borrow_mut().insert("/24-changed.txt".into());
    assert!(!nav.replay(
        &card,
        &mut { l },
        &mut metrics,
        |_| true,
        |_, _, _, _| panic!()
    ));
}

#[test]
fn fallback_and_freeze_allocation_failures() {
    for (skip, deny, success) in [(0, 1, false), (1, 1, true), (1, 2, false)] {
        let probe = Probe::new(Allocation::array::<Command>(36).unwrap());
        let (_, mut visit) = directory(24, 30);
        let mut fonts = Measured::default();
        probe.fail_after(skip, deny);
        assert_eq!(
            visit
                .render(layout(), &mut fonts, |_, _, _| Some(1))
                .is_ok(),
            success
        );
        assert_eq!(visit.model.hits().is_some(), success);
        assert_eq!(probe.counts().4, deny);
        if success {
            assert_eq!(probe.counts().0, 1)
        }
    }
    for skip in 0..2 {
        let (card, mut visit) = book();
        let mut fonts = Fonts::default();
        visit
            .render(layout(), &mut fonts, |_, _, _| Some(1))
            .unwrap();
        let probe = Probe::new(Allocation::new::<u8>());
        probe.fail_after(skip, 1);
        assert!(visit.freeze(|_| true, &fonts).is_none());
        assert_eq!(probe.counts().4, 1);
        probe.fail_after(skip, 1);
        let mut nav = None;
        visit.exit(|_| true, |r| nav = Some(r));
        assert_eq!(probe.counts().4, 2);
        let mut nav = nav.unwrap();
        probe.fail_next();
        assert!(!nav.replay(
            &card,
            &mut layout(),
            &mut fonts,
            |_| true,
            |_, _, _, _| panic!()
        ));
    }
}

fn popup_metrics(radius: u8) -> xp_ui::utility::Layout {
    let screen = Rect {
        x: 0,
        y: 0,
        w: 480,
        h: 792,
    };
    xp_ui::utility::Layout {
        screen,
        safe: screen,
        body_font: 1,
        popup_padding: 16,
        popup_gap: 8,
        selection_padding: 8,
        min_touch: 44,
        row_radius: radius,
        popup_radius: radius,
        popup_border: 2,
        ..Default::default()
    }
}

pub(super) fn stage_popup(key: row_presenter::Key<u32>, popup: &Options) -> Option<Frozen<u32>> {
    let mut commands = [Command::default(); 13];
    let mut text = [0; 600];
    let mut hits = [Interaction::default(); 4];
    let mut arena = Arena::new(&mut commands, &mut text, &mut hits).ok()?;
    let menu = options::Options {
        headline: &[(&popup.headline, 10 * popup.headline.len() as i16)],
        labels: &[b"Open".as_slice(), b"Delete", b"Rename"][..popup.actions.len()],
        first: 0,
        selection: 1,
    };
    menu.build(&mut arena, &popup_metrics(0), 24).ok()?;
    let scene = arena.finish(Refresh::Fast, 1).ok()?;
    Frozen::popup(key, &scene)
}

#[test]
fn frozen_overlay_matches_sdk_files_dialog_and_never_rebuilds_list() {
    let card = Card::new(&["/Book.epub"]);
    let mut visit = enter(&card, Launch::Books(b"/"));
    let mut fonts = Fonts::default();
    visit
        .render(layout(), &mut fonts, |_, _, _| Some(7))
        .unwrap();
    let mut popup = Options::default();
    visit.show_options(&mut popup).unwrap();
    popup.source = 7;
    let mut screen = Screen::new(|_: View<'_>, _: &[Command], _: &Feedback| -> Option<u32> {
        panic!("popup has precedence")
    });
    visit
        .render_frame(layout(), &mut fonts, &mut screen, &mut popup)
        .unwrap();
    assert_eq!((popup.submitted, popup.fallback), (1, 0));
    let rows = visit.freeze(|r| *r == 7, &fonts).unwrap();
    let key = rows.key;
    let mut saved = vec![popup.overlay.take().unwrap()];
    // Golden operations from FreeInkUI optionDialog with the fixed recorder
    // in test/ui_utility/oracle.cpp. Files supplies a subject, no title.
    for radius in [0, 12] {
        let metrics = popup_metrics(radius);
        let mut commands = [Command::default(); 13];
        let mut text = [0; 128];
        let mut hits = [Interaction::default(); 4];
        let mut arena = Arena::new(&mut commands, &mut text, &mut hits).unwrap();
        let menu = options::Options {
            headline: &[(&popup.headline, 90)],
            labels: &[b"Open", b"Delete", b"Rename"],
            first: 0,
            selection: 1,
        };
        menu.build(&mut arena, &metrics, 24).unwrap();
        let scene = arena.finish(Refresh::Fast, 1).unwrap();
        let rect = |x, y, w, h| Rect { x, y, w, h };
        let card = rect(60, 292, 360, 208);
        assert_eq!(scene.commands.len(), 9);
        assert_eq!(
            scene.commands[0],
            Command {
                rect: card,
                paint: 1,
                radius,
                corners: 15,
                ..Command::default()
            }
        );
        assert_eq!(
            scene.commands[1],
            Command {
                rect: card,
                kind: Kind::Stroke as u8,
                width: 2,
                radius,
                corners: 15,
                ..Command::default()
            }
        );
        assert_eq!(
            scene.commands[2],
            Command {
                rect: rect(195, 308, 90, 24),
                kind: Kind::Text as u8,
                font: 1,
                max_lines: 1,
                text_len: 9,
                ..Command::default()
            }
        );
        assert_eq!(scene.interactions[0].rect, card);
        assert_eq!(scene.hit(61, 293, 1).unwrap().action, 2);
        for (i, y) in [348, 396, 444].into_iter().enumerate() {
            let inverted = i == 1 && radius > 0;
            let paint = if i != 1 {
                1
            } else if inverted {
                0
            } else {
                2
            };
            assert_eq!(
                scene.commands[3 + 2 * i],
                Command {
                    rect: rect(76, y, 328, 40),
                    paint,
                    corners: 15,
                    radius,
                    ..Command::default()
                }
            );
            assert_eq!(
                scene.commands[4 + 2 * i],
                Command {
                    kind: Kind::Text as u8,
                    rect: rect(80, y + 2, 320, 36),
                    font: 1,
                    max_lines: 1,
                    align: 1,
                    paint: inverted.into(),
                    text_start: [10, 15, 22][i],
                    text_len: [4, 6, 6][i],
                    ..Command::default()
                }
            );
            assert_eq!(
                scene.hit(76, y - 2, 1),
                Some(Interaction {
                    rect: rect(76, y - 2, 328, 44),
                    action: 1,
                    value: i as i32,
                    generation: 1,
                    inputs: 1,
                    flags: 0
                })
            );
        }
        for skip in 0..2 {
            let probe = Probe::new(Allocation::array::<Command>(9).unwrap());
            probe.fail_after(skip, 1);
            assert!(Frozen::popup(key, &scene).is_none());
            assert_eq!(probe.counts().4, 1);
        }
        saved.push(Frozen::popup(key, &scene).unwrap());
    }
    popup.replace_during_submit = true;
    assert!(visit.present_options(&mut popup, &fonts).unwrap());
    assert_eq!((popup.submitted, popup.fallback), (1, 1));
    assert!(popup.overlay.is_none());
    popup.source = 7;
    popup.replace_during_submit = false;
    visit.commands[0].text_len ^= 1;
    assert!(visit.freeze(|_| true, &fonts).is_none());
    assert!(visit.present_options(&mut popup, &fonts).unwrap());
    assert_eq!(popup.fallback, 2);
    visit.exit(|_| true, |_| panic!("corrupt commands"));
    drop((popup, visit));
    for overlay in saved {
        for _ in 0..3 {
            assert!(rows.replay(key, |_, labels| labels.ends_with(b"Home\0Open\0Up\0Down\0")));
            assert!(overlay.replay(key, |cmds, labels| cmds.len() == 9
                && labels == b"Book.epub\0Open\0Delete\0Rename\0"));
            let mut stale = key;
            stale.source += 1;
            assert!(!overlay.replay(stale, |_, _| panic!()));
        }
    }
}

impl<S, H, R> Lock<S, H, R> for &Mutex<Model<S, H, R>> {
    fn with<T>(&mut self, f: impl FnOnce(&mut Model<S, H, R>) -> T) -> T {
        f(&mut self.lock().unwrap())
    }
}

#[test]
fn render_race_generation_source_and_teardown() {
    for race in ["generation", "source", "teardown", "policy", "current"] {
        let model = Mutex::new(Model::<_, _, u32>::new(State::new(0, false)));
        let render = Mutex::new(());
        let resources = Mutex::new(());
        let pending = Barrier::new(2);
        let resume = Barrier::new(2);
        std::thread::scope(|threads| {
            let paint = threads.spawn(|| {
                let _token = render.lock().unwrap();
                let rows = resources.lock().unwrap();
                let mut surface = Screen::new(());
                let result = row_presenter::present(
                    &mut &model,
                    &mut surface,
                    |snapshot, target| {
                        assert_eq!(snapshot.state.list.pending_scroll, 0);
                        assert!(model.try_lock().is_ok());
                        target.live = Some(42);
                        pending.wait();
                        resume.wait();
                        if race == "source" {
                            target.live = Some(43)
                        }
                        drop(rows);
                        Ok(Prepared {
                            source: 42,
                            hits: &17,
                            feedback: (),
                        })
                    },
                    |state, gate, _, _| {
                        assert!(resources.try_lock().is_ok());
                        if race == "policy" {
                            return gate.publish(false);
                        }
                        state.list.selected = 9;
                        gate.publish(true)
                    },
                    |_, _, _| panic!("stale render is not a layout failure"),
                );
                (result, surface)
            });
            pending.wait();
            assert!(render.try_lock().is_err());
            assert!(resources.try_lock().is_err());
            {
                let mut m = model.lock().unwrap();
                assert!(m.hits().is_none());
                match race {
                    "generation" => m.changed(),
                    "teardown" => m.close(),
                    _ => {}
                }
            }
            resume.wait();
            let (result, surface) = paint.join().unwrap();
            let m = model.lock().unwrap();
            if race == "current" {
                assert!(m.current(result.unwrap().0));
                assert_eq!(m.hits(), Some(&17));
                assert_eq!(surface.transfers, 1);
                return;
            }
            assert!(m.hits().is_none());
            assert_eq!(m.state.list.selected, 0);
            assert_eq!(surface.transfers, 0);
            assert_eq!(surface.live, (race == "source").then_some(43));
            assert_eq!(surface.queued, usize::from(race != "teardown"));
            assert_eq!(
                result,
                Err(if race == "teardown" {
                    Failure::Closed
                } else {
                    Failure::Stale
                })
            );
        });
    }
}

#[test]
fn cut_reuse_checks_face_width_and_generation() {
    let clip = Rect {
        x: 0,
        y: 0,
        w: 200,
        h: 20,
    };
    let label = Command {
        kind: Kind::TextHandle as u8,
        resource: 1,
        max_lines: 2,
        font: 3,
        rect: Rect { h: 40, ..clip },
        ..Command::default()
    };
    let mut commands = [
        Command {
            kind: Kind::Clear as u8,
            ..Command::default()
        },
        Command {
            kind: Kind::Clip as u8,
            rect: clip,
            ..Command::default()
        },
        label,
    ];
    let mut cuts = Cuts::read(Some(4), &[]);
    let name = b"one two three";
    cuts.measure(1, (3, 0), 200, Some(4), || {
        Ok((32, Cuts::split(name, b"one", "two…".as_bytes())))
    })
    .unwrap();
    let lines = [(4, b"one".to_vec()), (20, "two…".as_bytes().to_vec())];
    let paint = |cuts: &Cuts, label: &Command, generation| {
        let mut runs = Vec::new();
        let done = cuts.paint(label, generation, name, 16, |cmd, s| {
            assert_eq!(cmd.max_lines, 0);
            runs.push((cmd.rect.y, s.to_vec()));
        });
        (done, runs)
    };
    assert_eq!(paint(&cuts, &label, 4), (true, lines.to_vec()));
    cuts.save(&mut commands, Some(4));
    // A second line below the clip is drawn again, so the saved row has no trace of it.
    assert_eq!(commands[2].radius, 0);
    let mut cuts = Cuts::read(Some(4), &commands);
    assert_eq!(paint(&cuts, &label, 4), (true, lines.to_vec()));
    let refused = (false, Vec::new());
    assert_eq!(paint(&cuts, &label, 5), refused);
    assert_eq!(paint(&cuts, &Command { font: 4, ..label }, 4), refused);
    let narrow = Rect {
        w: 199,
        ..label.rect
    };
    assert_eq!(
        paint(
            &cuts,
            &Command {
                rect: narrow,
                ..label
            },
            4
        ),
        refused
    );
    assert_eq!(paint(&Cuts::read(Some(5), &commands), &label, 5), refused);
    assert_eq!(
        cuts.measure(1, (3, 0), 199, Some(4), || Ok((13, None)))
            .unwrap(),
        13
    );
    assert!(Cuts::split(name, b"one", b"xyz").is_none());
}

#[test]
fn held_touch_retry_and_picker_hints() {
    let card = Card::new(&["/Update.bin"]);
    let mut visit = enter(&card, Launch::PickFirmware);
    let mut fonts = Fonts::default();
    assert!(visit.render(layout(), &mut fonts, |_, _, _| None).is_err());
    let mut event = |flags| {
        visit.update(
            Input {
                touch_flags: flags,
                ..Input::default()
            },
            true,
            false,
            false,
            (0, 0),
        )
    };
    assert_eq!(event(model::TOUCH_HELD).effect.invalidate, 0);
    assert_eq!(event(model::TOUCH_RELEASED).consumed, 1);
    assert_eq!(event(model::TOUCH_PRESSED).effect.invalidate, 1);
    assert_eq!(event(model::TOUCH_PRESSED).effect.invalidate, 0);
    visit
        .render(layout(), &mut fonts, |_, _, _| Some(42))
        .unwrap();
    let saved = visit.freeze(|_| true, &fonts).unwrap();
    assert!(saved.replay(saved.key, |_, s| s.ends_with(b"Back\0Select\0Up\0Down\0")));
    assert_eq!(
        visit
            .update(
                Input {
                    touch_flags: model::TOUCH_RELEASED,
                    ..Input::default()
                },
                true,
                false,
                false,
                (0, 0)
            )
            .consumed,
        1
    );
    let calls = Cell::new(0);
    assert!(visit
        .freeze(
            |_| {
                calls.set(calls.get() + 1);
                calls.get() == 1
            },
            &fonts
        )
        .is_none());
    visit
        .render(layout(), &mut fonts, |_, _, _| Some(42))
        .unwrap();
    let next = visit.freeze(|_| true, &fonts).unwrap();
    assert!(!saved.replay(next.key, |_, _| panic!()));
}

#[test]
fn files_loan_races_input_and_rejects_retired_generation() {
    let model = Mutex::new(Model::<_, hits::Layout, u32>::new(State::new(0, false)));
    let pending = Barrier::new(2);
    let resume = Barrier::new(2);
    std::thread::scope(|scope| {
        let render = scope.spawn(|| {
            let (_, mut visit) = directory(42, 12);
            let mut screen = Screen::new(|v: View<'_>, _: &[Command], _: &Feedback| {
                assert!(v.get(24).is_none());
                pending.wait();
                resume.wait();
                Some(1)
            });
            let (_, frame) = visit.frame();
            assert_eq!(
                frame.paint(
                    &mut &model,
                    layout(),
                    &mut Fonts::default(),
                    &mut screen,
                    &mut Default::default()
                ),
                Err(Failure::Stale)
            );
            assert_eq!((screen.live, screen.transfers, screen.queued), (None, 0, 1));
        });
        pending.wait();
        {
            let mut m = model.lock().unwrap();
            m.state.list.pending_scroll = 2;
            m.changed();
        }
        resume.wait();
        render.join().unwrap();
        let m = model.lock().unwrap();
        assert_eq!(m.state.list.pending_scroll, 2);
        assert!(!m.gate.failed() && m.hits().is_none());
    });
}

#[test]
fn path_offsets_are_utf8_boundaries_and_footer_copy_is_terminated() {
    let path = format!("/{}", "한".repeat(140));
    let card = Card::new(&[&format!("{path}/")]);
    let mut visit = enter(&card, Launch::Books(path.as_bytes()));
    let mut metrics = Measured {
        measure_path: true,
        ..Default::default()
    };
    for width in [400, 180] {
        let mut l = layout();
        l.theme.safe.w = width;
        visit
            .render(l, &mut metrics, |view, _, f| {
                assert_eq!(f.path_truncated, 1);
                let suffix = &path.as_bytes()[f.path_start as usize..];
                assert_eq!(suffix.len(), if width == 400 { 396 } else { 177 });
                let mut buf = [0xff; 256];
                let n = suffix.len().min(252);
                let displayed = view.path_text(f, &mut buf).unwrap();
                assert_eq!(&displayed[..3], "…".as_bytes());
                assert_eq!(&displayed[3..], &suffix[..n]);
                assert_eq!(buf[n + 3], 0);
                Some(1)
            })
            .unwrap();
        let frozen = visit.freeze(|_| true, &metrics.chrome).unwrap();
        assert!(frozen.replay(frozen.key, |_, labels| labels.ends_with(b"Back\0\0\0\0")));
    }
}

#[test]
fn band_refusal_falls_back_only_on_buffered_boards() {
    struct Panel {
        bands: bool,
        resident: bool,
        steps: Vec<&'static str>,
        live: Option<u32>,
    }
    impl Surface<u32> for Panel {
        fn uses_bands(&self) -> bool {
            self.bands
        }
        fn wait_for_input(&self) -> bool {
            self.resident
        }
        fn source(&self) -> Option<u32> {
            self.live
        }
        fn forget(&mut self, _: u32) {
            self.live = None;
            self.steps.push("forget")
        }
        fn requeue(&mut self) {
            panic!()
        }
        fn transfer(&mut self) {
            self.steps.push("transfer")
        }
    }
    impl ListTarget<u32> for Panel {
        fn band(&mut self, _: Loan<'_>, _: &mut Cuts) -> Option<u32> {
            self.steps.push("band");
            None
        }
        fn buffered(&mut self, _: Loan<'_>) -> Option<u32> {
            self.steps.push("buffer");
            self.live = Some(13);
            self.live
        }
    }
    for (bands, resident, expected) in [
        (true, true, &["band"][..]),
        (true, false, &["band", "buffer", "transfer"][..]),
        (false, false, &["buffer", "transfer"][..]),
    ] {
        let (_, mut visit) = book();
        let mut panel = Panel {
            bands,
            resident,
            steps: Vec::new(),
            live: None,
        };
        let mut fonts = Fonts::default();
        assert_eq!(
            visit.paint(layout(), &mut fonts, &mut panel).is_err(),
            resident
        );
        assert_eq!(panel.steps, expected);
        assert_eq!(visit.model.hits().is_none(), resident);
        panel.steps.clear();
        let mut bad = layout();
        bad.side_padding = -1;
        assert_eq!(
            visit.paint(bad, &mut fonts, &mut panel),
            Err(Failure::Rejected(Error::Invalid))
        );
        assert_eq!(
            panel.steps,
            if resident { &[][..] } else { &["forget"][..] }
        );
        assert!(visit.model.hits().is_none());
    }
}

#[test]
fn reserve_recovers_last_request_and_clamps_at_128() {
    let probe = Probe::new(Allocation::array::<Command>(36).unwrap());
    let mut arena = Commands::default();
    arena.reserve(32).unwrap();
    probe.fail_after(0, 2);
    assert_eq!(arena.grow(true), Err(Error::Capacity));
    assert!(arena.is_empty());
    arena.reserve(32).unwrap();
    assert_eq!(arena.len(), 36);
    assert_eq!(probe.counts(), (2, 1, 0, 1, 2));
    for expected in [52, 68, 84, 100, 116, 128] {
        arena.grow(true).unwrap();
        assert_eq!(arena.len(), expected);
    }
    assert_eq!(arena.grow(true), Err(Error::Capacity));
    assert_eq!(arena.reserve(129), Err(Error::Capacity));
    assert_eq!(arena.len(), 128);
}
