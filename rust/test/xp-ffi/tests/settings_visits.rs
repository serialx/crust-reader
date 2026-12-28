#![forbid(unsafe_code)]
use crust_app::settings::{
    buttons::{Change, Edges, Remap},
    clock::{self, SyncResult},
    ids::*,
    section::{
        rows::{Control, Descriptor, Device, Entry, Group},
        *,
    },
};
#[derive(Debug, PartialEq, Eq)]
enum Event {
    Set(u16, u8),
    Timeout(u8),
    Save,
    Rebuild,
    Theme,
    Minutes(u8),
    Dictionary(Vec<u8>),
    Plugins(bool),
    Subscriptions,
    Font(Vec<u8>),
    NetworkReturned,
}
use Event::*;
#[derive(Default)]
struct Store {
    reset: bool,
    select: Option<(i32, u16)>,
    timeout: u8,
    screen: bool,
    trace: Vec<Event>,
    font_result: FontResult,
    home_resets: usize,
}
impl Edits for Store {
    fn reset_ui(&mut self) {
        self.reset = true;
    }
    fn select(&mut self, i: i32, n: u16) {
        self.select = Some((i, n));
    }
    fn reset_home_input(&mut self) {
        self.home_resets += 1;
    }
    fn set(&mut self, i: u16, field: Field, v: u8) {
        match field {
            Field::SleepScreen => self.screen = v == 6,
            Field::ResumeTimeout => self.timeout = v,
            _ => {}
        }
        self.trace.push(Set(i, v));
    }
    fn sleep(&self) -> (u8, bool) {
        (self.timeout, self.screen)
    }
    fn timeout(&mut self, v: u8) {
        self.timeout = v;
        self.trace.push(Timeout(v));
    }
    fn save(&mut self) {
        self.trace.push(Save);
    }
    fn rebuild(&mut self) -> u16 {
        self.trace.push(Rebuild);
        1
    }
    fn change_theme(&mut self) {
        self.trace.push(Theme);
    }
    fn interval(&mut self, v: u8) {
        self.trace.push(Minutes(v));
    }
    fn dictionary(&mut self, f: &[u8]) {
        self.trace.push(Dictionary(f.to_vec()));
    }
    fn plugins(&mut self, on: bool) {
        self.trace.push(Plugins(on));
    }
    fn subscriptions(&mut self) {
        self.trace.push(Subscriptions);
    }
    fn apply_font(&mut self, f: &[u8]) -> FontResult {
        self.trace.push(Font(f.to_vec()));
        self.font_result
    }
    fn network_returned(&mut self) {
        self.trace.push(NetworkReturned);
    }
}

fn visit(section: u8, group: Group) -> (Visit, Store) {
    let mut v = Visit::new(section, group).unwrap();
    let mut s = Store::default();
    v.enter(&mut s);
    assert_eq!(s.trace, [Timeout(0), Rebuild]);
    s.trace.clear();
    (v, s)
}

fn choose(v: &mut Visit, s: &mut Store, row: Row) -> Action {
    v.activate(0, Some(row), s, None)
}

#[test]
fn control_groups_share_long_press_and_keep_the_front_tail_order() {
    let all = [
        Control::LongPressMenu,
        Control::LongPress,
        Control::Front,
        Control::Other,
        Control::Side,
        Control::Touch,
        Control::Power,
    ]
    .map(|control| Descriptor {
        category: 3,
        field: 0,
        text: false,
        theme: false,
        control,
    });
    let project = |group, touch| {
        let mut result = Vec::new();
        visit(SECTION_CONTROLS, group).0.project(
            all.iter().copied().enumerate(),
            &Device {
                caps: if touch { 24 } else { 8 },
                touch,
                ..Device::default()
            },
            |row| result.push(row),
        );
        result
    };
    use Entry::{Action, Setting};
    assert_eq!(
        project(Group::Root, false),
        [
            Action(ACTION_HOME_BUTTON),
            Entry::Group(Group::Power),
            Entry::Group(Group::Front),
            Entry::Group(Group::Side),
            Entry::Group(Group::Touch),
            Setting(3)
        ]
    );
    assert_eq!(
        project(Group::Root, true),
        [
            Action(ACTION_HOME_BUTTON),
            Entry::Group(Group::Power),
            Entry::Group(Group::Side),
            Entry::Group(Group::Touch),
            Setting(3)
        ]
    );
    assert_eq!(
        project(Group::Front, false),
        [
            Action(ACTION_REMAP_FRONT_BUTTONS),
            Setting(2),
            Setting(1),
            Setting(0)
        ]
    );
    assert_eq!(project(Group::Side, false), [Setting(1), Setting(4)]);
    assert_eq!(
        project(Group::Front, true),
        [Setting(2), Setting(1), Setting(0)]
    );
    let (mut v, mut s) = visit(SECTION_CONTROLS, Group::Root);
    assert_eq!(
        v.activate(0, Some(Row::Group(Group::Power)), &mut s, None),
        crust_app::settings::section::Action::Group(Group::Power)
    );
    v.returned(None, &mut s);
    assert!(s.trace.is_empty());
}

#[test]
fn shared_row_filters_insertions_and_capabilities() {
    use Entry::*;
    let all = [
        (0, 0),
        (0, 2),
        (0, 1),
        (1, 0),
        (1, 3),
        (2, 0),
        (2, 0),
        (3, 5),
    ]
    .map(|(category, field)| Descriptor {
        category,
        field,
        theme: category == 1 && field == 0,
        text: false,
        control: Control::Other,
    });
    let mut all = all;
    all[5].text = true;
    let rows = |id| {
        let mut result = Vec::new();
        visit(id, crust_app::settings::section::rows::Group::Root)
            .0
            .project(
                all.iter().copied().enumerate(),
                &Device {
                    caps: 1 | 2 | 32,
                    calibrate: true,
                    ..Device::default()
                },
                |row| result.push(row),
            );
        result
    };
    assert_eq!(
        rows(0),
        [
            Action(ACTION_LANGUAGE),
            Action(ACTION_KEYBOARD_LAYOUTS),
            Setting(0),
            Action(ACTION_CLOCK_SETTINGS),
            Action(ACTION_CHECK_FOR_UPDATES),
            Action(ACTION_SD_FIRMWARE_UPDATE),
            Action(ACTION_ABOUT)
        ]
    );
    assert_eq!(rows(1), [Setting(1), Setting(3), UiFont, Calibrate]);
    assert_eq!(
        rows(2),
        [
            Action(ACTION_TEXT_SETTINGS),
            Action(ACTION_DOWNLOAD_FONTS),
            Setting(6),
            Action(ACTION_CUSTOMISE_STATUS_BAR),
            Action(ACTION_CLEAR_CACHE)
        ]
    );
    assert_eq!(
        rows(3),
        [Group(crust_app::settings::section::rows::Group::Front)]
    );
    assert_eq!(rows(4), [Setting(2), RebuildLibrary]);
    assert_eq!(
        rows(5),
        [
            Action(ACTION_NETWORK),
            Action(ACTION_BLUETOOTH),
            Action(ACTION_KOREADER_SYNC),
            Action(ACTION_OPDS_BROWSER),
            Action(ACTION_PLUGINS)
        ]
    );
}
#[test]
fn quick_resume_precedes_save_and_preserves_a_manual_timeout() {
    for manual in [false, true] {
        let (mut v, mut s) = visit(SECTION_DISPLAY, Group::Root);
        if manual {
            assert_eq!(
                choose(&mut v, &mut s, Row::Choice(Field::ResumeTimeout, 0, 2)),
                Action::Changed
            );
            assert_eq!(s.trace, [Set(0, 1), Timeout(1), Save, Rebuild]);
            s.trace.clear();
        }
        for (old, new, timeout) in [(0, 6, 1), (6, 0, u8::from(manual))] {
            assert_eq!(
                choose(&mut v, &mut s, Row::Choice(Field::SleepScreen, old, 7)),
                Action::Picker(old)
            );
            v.confirm(Some(usize::from(new)), None, &mut s);
            assert_eq!(s.trace, [Set(0, new), Timeout(timeout), Save, Rebuild]);
            s.trace.clear();
        }
    }
}

#[test]
fn dictionary_immediate_and_popup_picks_copy_the_chosen_label_before_saving() {
    let (mut v, mut s) = visit(SECTION_READER, Group::Root);
    let mut label = b"folder".to_vec();
    let choices = |count| Row::Choice(Field::Dictionary, 0, count);
    assert_eq!(
        v.activate(0, Some(choices(2)), &mut s, Some(&label)),
        Action::Changed
    );
    label.fill(b'x');
    assert_eq!(
        s.trace,
        [Dictionary(b"folder".to_vec()), Timeout(0), Save, Rebuild]
    );
    for (index, folder) in [(0, &b""[..]), (2, &b"two"[..])] {
        s.trace.clear();
        assert_eq!(choose(&mut v, &mut s, choices(3)), Action::Picker(0));
        v.confirm(Some(index), Some(b"two"), &mut s);
        assert_eq!(
            s.trace,
            [Dictionary(folder.to_vec()), Timeout(0), Save, Rebuild]
        );
    }
    s.trace.clear();
    choose(&mut v, &mut s, choices(3));
    assert_eq!(v.confirm(Some(1), None, &mut s), Action::None);
    let (mut library, mut store) = visit(SECTION_LIBRARY, Group::Root);
    assert_eq!(
        choose(&mut library, &mut store, Row::RebuildLibrary),
        Action::RebuildLibrary
    );
    assert!(s.trace.is_empty() && store.trace.is_empty());
    assert_eq!(store.home_resets, 1);
}

#[test]
fn plugins_interval_and_controls_handle_cancellation_separately() {
    let (mut v, mut s) = visit(SECTION_CONTROLS, Group::Root);
    assert_eq!(
        choose(&mut v, &mut s, Row::Group(Group::Side)),
        Action::Group(Group::Side)
    );
    v.returned(None, &mut s);
    for minutes in [None, Some(15)] {
        assert_eq!(choose(&mut v, &mut s, Row::Interval), Action::Interval);
        v.returned(minutes, &mut s);
        v.returned(Some(20), &mut s);
    }
    assert_eq!(s.trace, [Minutes(15), Save]);
    s.trace.clear();
    for selection in [None, Some(2), Some(0)] {
        assert_eq!(
            choose(&mut v, &mut s, Row::Plugins(false)),
            Action::Picker(1)
        );
        v.confirm(selection, None, &mut s);
    }
    assert_eq!(s.trace, [Plugins(true), Save, Subscriptions, Rebuild]);
}

#[test]
fn font_rollbacks_and_reloads_do_not_write_settings() {
    for (outcome, action, expected) in [
        (FontResult::Failed, Action::FontFailed, &[][..]),
        (FontResult::Unchanged, Action::None, &[]),
        (FontResult::Reloaded, Action::Changed, &[Rebuild]),
        (FontResult::Changed, Action::Changed, &[Save, Rebuild]),
    ] {
        let (mut v, mut s) = visit(SECTION_DISPLAY, Group::Root);
        s.font_result = outcome;
        assert_eq!(choose(&mut v, &mut s, Row::UiFont), Action::UiFont);
        assert_eq!(v.confirm(Some(0), None, &mut s), action);
        assert_eq!(s.trace[0], Font(Vec::new()));
        assert_eq!(&s.trace[1..], expected);
        assert_eq!(!s.reset, matches!(outcome, FontResult::Unchanged));
    }
}

#[test]
fn large_font_catalog_does_not_wrap_the_choice_to_default() {
    let (mut v, mut s) = visit(SECTION_DISPLAY, Group::Root);
    assert_eq!(choose(&mut v, &mut s, Row::UiFont), Action::UiFont);
    assert_eq!(
        v.confirm(Some(256), Some(b"family"), &mut s),
        Action::Changed
    );
    assert_eq!(s.trace[0], Font(b"family".to_vec()));
}

#[test]
fn rejected_launch_and_child_back_have_distinct_save_policies() {
    for child in ACTION_REMAP_FRONT_BUTTONS..=ACTION_ABOUT {
        if child == ACTION_PLUGINS {
            continue;
        }
        let (mut v, mut s) = visit(0, Group::Root);
        let row = Row::Action(child);
        assert_eq!(choose(&mut v, &mut s, row), Action::Child(child));
        v.launch_failed();
        v.returned(None, &mut s);
        assert!(s.trace.is_empty());
        assert_eq!(choose(&mut v, &mut s, row), Action::Child(child));
        v.returned(None, &mut s);
        v.returned(None, &mut s);
        let expected: &[Event] = match child {
            ACTION_TEXT_SETTINGS => &[Rebuild],
            ACTION_NETWORK => &[Save, NetworkReturned],
            ACTION_KEYBOARD_LAYOUTS | ACTION_HOME_BUTTON | ACTION_ABOUT => &[],
            ACTION_DOWNLOAD_FONTS | ACTION_LANGUAGE => &[Save, Rebuild],
            _ => &[Save],
        };
        assert_eq!(s.trace, expected, "child {child}");
    }
}

#[test]
fn remap_waits_for_release_and_keeps_the_first_override() {
    for (up, down, expected) in [
        (false, false, Change::Assign([3, 2, 1, 0])),
        (true, false, Change::Assign([0, 1, 2, 3])),
        (false, true, Change::Back),
    ] {
        let mut r = Remap::default();
        let event = |up_released, down_released, held| Edges {
            up_released,
            down_released,
            held,
            now_ms: 1,
        };
        for button in (0..4).rev() {
            assert_eq!(
                r.input(event(false, false, true), button),
                Change::Repaint { haptic: false }
            );
        }
        assert_eq!(r.input(event(up, down, true), -1), Change::Idle);
        assert_eq!(r.input(event(down, up, false), -1), expected);
    }
}

#[test]
fn clock_commit_only_follows_success() {
    use core::cell::Cell;
    for (online, ok, result) in [
        (false, true, SyncResult::Disconnected),
        (true, false, SyncResult::Failed),
        (true, true, SyncResult::Synced),
    ] {
        let called = Cell::new(0);
        assert_eq!(
            clock::sync(
                online,
                || {
                    called.set(1);
                    ok
                },
                || {
                    assert_eq!(called.get(), 1);
                    called.set(2)
                }
            ),
            result
        );
        assert_eq!(called.get(), u8::from(online) + u8::from(online && ok));
    }
}
#[test]
fn recorded_text_navigation() {
    use crust_app::{
        settings::text::Action,
        settings_widgets::{text_input, Tab, Text as State},
    };
    use xp_ui::model::*;
    let events = [
        (1, 0, 1, 100, 0),
        (0, 1, 0, 150, 50),
        (2, 0, 2, 200, 0),
        (0, 2, 0, 250, 50),
        (0, 8, 0, 300, 0),
        (1, 0, 1, 400, 0),
        (0, 0, 1, 901, 501),
        (0, 0, 1, 1401, 1001),
        (0, 0, 1, 1402, 1002),
        (0, 1, 0, 1450, 1050),
        (2, 0, 2, 1600, 0),
        (0, 0, 2, 2101, 501),
        (0, 2, 0, 2150, 550),
        (0, 8, 0, 2200, 0),
        (0, 4, 0, 2300, 0),
    ];
    let mut expected = include_str!("../../../../test/text_settings/navigation.golden").lines();
    let map = |n: u32| {
        if n == 1 {
            NAV_NEXT
        } else if n == 2 {
            NAV_PREVIOUS
        } else if n == 4 {
            BACK
        } else if n == 8 {
            CONFIRM
        } else {
            0
        }
    };
    for tab in 0..4 {
        for ring in 0..5 {
            let mut s = State::new(tab, 0, 0, 3, 5, 0);
            s.tabs = [Tab(ListState::new(1)); 4];
            s.tabs[usize::from(tab)].0.selected = ring;
            for (p, r, h, t, d) in events {
                let e = text_input(
                    &mut s,
                    &Input {
                        pressed: map(p),
                        released: map(r),
                        held: map(h),
                        now_ms: t,
                        held_ms: d,
                        ..Input::default()
                    },
                );
                let action = match e {
                    Action::Back => -2,
                    Action::Open { row, .. } => row,
                    _ => -1,
                };
                let actual = std::format!(
                    "{} {} {} {} {} {} {} {} {}",
                    s.tab,
                    s.tabs[0].0.selected,
                    s.tabs[1].0.selected,
                    s.tabs[2].0.selected,
                    s.tabs[3].0.selected,
                    action,
                    u8::from(e.redraw()),
                    s.started_on_tabs,
                    s.last_repeat
                );
                assert_eq!(Some(actual.as_str()), expected.next());
            }
        }
    }
    assert_eq!(expected.next(), None);
}
#[test]
fn edits_match_settings_encoding() {
    use crust_app::{settings::text::*, settings_widgets::Text as State};
    for value in 0..=255 {
        let values = Values {
            fields: [value; 11],
        };
        for tab in 2..4 {
            let s = State::new(tab, 0, 0, 1, 1, 0);
            for row in 0..s.count() {
                let edit = s.edit(row, values);
                let field = if tab == 2 { row as u8 } else { row as u8 + 7 };
                assert_eq!(edit.field, field);
                if field == 3 || field >= 7 {
                    assert_eq!(edit.kind, SAVE);
                    assert_eq!(edit.value, i32::from(value == 0));
                } else {
                    assert_eq!(edit.kind, OPTIONS);
                    assert!(edit.selected < edit.count);
                }
            }
        }
    }
    assert_eq!(choice(Field::Word as u8, 6), 200);
    assert_eq!(choice(Field::Margin as u8, 7), 40);
}
#[test]
fn publication_does_not_replace_new_input() {
    use crust_app::settings_widgets::{text_input, Text as State};
    use xp_ui::model::{Input, NAV_NEXT};
    let mut live = State::new(2, 0, 0, 1, 1, 0);
    let mut rendered = live;
    text_input(
        &mut live,
        &Input {
            pressed: NAV_NEXT,
            ..Input::default()
        },
    );
    rendered.tabs[2].0.drawn = 4;
    rendered.tabs[2].0.top = 1;
    live.publish(&rendered, 0);
    assert_eq!(live.tabs[2].0.selected, 1);
    assert_eq!(live.tabs[2].0.follow, 1);
    assert_eq!(live.tabs[2].0.drawn, 4);
}

#[test]
fn popup_precedes_waiting_and_input_and_a_failed_push_does_not_connect() {
    use crust_app::settings::{clock, screen::*};
    assert_eq!(
        poll(true, false, true, || panic!()),
        Poll::Popup {
            dismissed: true,
            repaint: true
        }
    );
    assert_eq!(poll(false, false, false, || true), Poll::Waiting);
    assert_eq!(poll(false, false, false, || false), Poll::Sample);
    let sync = Screen::Clock(clock::Screen::Sync);
    assert_eq!(sync.entered(false, || panic!()), Step::Back);
    assert_eq!(sync.entered(true, || false), Step::Connect);
    assert_eq!(sync.failed_push(), Step::Back);
    assert_eq!(
        Screen::Clock(clock::Screen::Timezone).failed_push(),
        Step::Paint
    );
    assert_eq!(Screen::editor(None).result(), Return::SectionComplete);
    assert_eq!(
        Screen::editor(Some(crust_app::settings::menu::Menu::About)).result(),
        Return::Closed
    );
}
#[test]
fn rejected_and_stale_paints_publish_no_hits() {
    use crust_app::settings_widgets::navigation::{InputResult, Navigation};
    use xp_ui::{
        model::{Input, BACK, CONFIRM},
        runtime::Publication,
    };
    let mut nav = Navigation::default();
    let old = nav.state;
    nav.reset_ui();
    assert_eq!(nav.publish(&old, 0, Default::default()), Publication::Stale);
    assert!(nav.hits.is_none());
    let fresh = nav.state;
    assert_eq!(
        nav.publish(&fresh, 0, Default::default()),
        Publication::Current
    );
    nav.reject(true);
    assert!(nav.hits.is_none());
    assert_eq!(nav.input(Input::default(), 6), InputResult::Idle);
    assert_eq!(
        nav.input(
            Input {
                pressed: CONFIRM,
                ..Default::default()
            },
            6
        ),
        InputResult::Repaint
    );
    assert_eq!(
        nav.input(
            Input {
                released: BACK,
                ..Default::default()
            },
            6
        ),
        InputResult::Back
    );
}
#[test]
fn zone_saves_before_application_but_dst_applies_before_save() {
    use core::{
        cell::RefCell,
        sync::atomic::{AtomicU16, AtomicU8},
    };
    use crust_app::settings::{
        clock::{Result, Screen},
        store::{live::PREFIX, values::at},
        Settings,
    };
    let bytes = [const { AtomicU8::new(0) }; PREFIX];
    let (mask, resume) = (AtomicU16::new(0), AtomicU8::new(0));
    let s = Settings::new(&bytes, &mask, &resume);
    let events = RefCell::new(Vec::new());
    let save = || {
        events
            .borrow_mut()
            .push(("save", s.get(at::clockTimezone), s.get(at::clockDst)))
    };
    let apply = || {
        events
            .borrow_mut()
            .push(("apply", s.get(at::clockTimezone), s.get(at::clockDst)))
    };
    assert_eq!(Screen::Timezone.activate(5, s, save, apply), Result::Back);
    assert_eq!(
        Screen::Menu.activate(u16::from(CLOCK_DST), s, save, apply),
        Result::Redraw
    );
    assert_eq!(Screen::Timezone.activate(256, s, save, apply), Result::Stay);
    assert_eq!(
        *events.borrow(),
        [
            ("save", 5, 0),
            ("apply", 5, 0),
            ("apply", 5, 1),
            ("save", 5, 1)
        ]
    );
}
#[test]
fn popup_eats_text_back_and_no_input_is_reused_after_failure() {
    use core::cell::{Cell, RefCell};
    use crust_app::settings_widgets::text_visit::{Model, Visit};
    use xp_ui::model::{Input, BACK};
    #[derive(Default)]
    struct TextHost(RefCell<Model>, Cell<u8>);
    impl Visit for TextHost {
        fn with_model<R>(&self, f: impl FnOnce(&mut Model) -> R) -> R {
            f(&mut self.0.borrow_mut())
        }
        fn repaint(&self) {
            self.1.set(self.1.get() + 1)
        }
        fn haptic(&self) {
            panic!()
        }
        fn activate(&self, _: i32) {
            panic!()
        }
    }
    let t = TextHost::default();
    let back = Input {
        released: BACK,
        ..Default::default()
    };
    t.0.borrow_mut().gate.reject();
    assert!(!t.input(back, true, true));
    assert_eq!(t.1.get(), 1);
    assert!(t.input(back, false, false));
    assert_eq!(t.1.get(), 2);
}
