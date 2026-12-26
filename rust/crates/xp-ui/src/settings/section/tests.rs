#![allow(unsafe_code)]
extern crate std;
use super::{
    rows::{Control, Descriptor, Device, Entry},
    *,
};
use crate::{
    ffi::{Buffer, SceneView},
    model::*,
    scene::{Command, Rect},
    settings::{
        settings_ffi,
        tests::{layout, services},
    },
};
use core::{alloc::Layout, cell::Cell, ptr};
use std::vec::Vec;

std::thread_local! { static FAIL: Cell<bool> = const { Cell::new(false) }; }
struct Heap;
// SAFETY: every zeroed bank is released with its original layout by Commands.
unsafe impl Memory for Heap {
    fn allocate(layout: Layout) -> *mut u8 {
        if FAIL.with(|f| f.replace(false)) {
            ptr::null_mut()
        } else {
            unsafe { std::alloc::alloc_zeroed(layout) }
        }
    }
    unsafe fn release(pointer: *mut u8, layout: Layout) {
        unsafe { std::alloc::dealloc(pointer, layout) }
    }
}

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

fn visit(section: u8, group: Group) -> (Harness<Heap>, Store) {
    let mut store = Store::default();
    let v = Harness::enter(section, group, &mut store).unwrap();
    assert_eq!(store.trace, [Timeout(0), Rebuild]);
    store.trace.clear();
    (v, store)
}

#[test]
fn entry_bounds_groups_and_allocation_failure_precede_any_writes() {
    for raw in 0..=255 {
        for g in [
            Group::Root,
            Group::Power,
            Group::Side,
            Group::Front,
            Group::Touch,
        ] {
            let mut store = Store::default();
            let allowed = raw < 6 && (g == Group::Root || raw == SECTION_CONTROLS);
            assert_eq!(
                Harness::<Heap>::enter(raw, g, &mut store).is_some(),
                allowed
            );
            assert_eq!(store.trace.is_empty(), !allowed);
        }
    }
    FAIL.with(|f| f.set(true));
    let mut store = Store::default();
    assert!(Harness::<Heap>::enter(0, Group::Root, &mut store).is_none());
    assert!(store.trace.is_empty());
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
        v.activate(0, &[Row::Group(Group::Power)], &mut s, None),
        super::Action::Group(Group::Power)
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
        visit(id, super::Group::Root).0.project(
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
    assert_eq!(rows(3), [Group(super::Group::Front)]);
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
fn painted_commands_and_hits_match_the_shared_list() {
    for section in 0..6 {
        for touch in [0, 1] {
            let (mut v, _) = visit(section, Group::Root);
            let mut l = layout();
            l.kind = SECTION;
            l.touch = touch;
            l.list.row_height = 40;
            let count = 12;
            let mut commands = [Command::default(); 128];
            let buffer = Buffer {
                commands: commands.as_mut_ptr(),
                hits: ptr::null_mut(),
                command_capacity: 128,
                hit_capacity: 0,
            };
            let mut wire = unsafe { core::mem::zeroed::<SceneView>() };
            let mut hits = hits::Layout::default();
            let mut next = ListState::default();
            // SAFETY: all buffers are disjoint, live for the call and have their declared lengths.
            assert_eq!(
                unsafe {
                    settings_ffi::view(
                        &v.navigation.state,
                        &l,
                        &services(count),
                        &buffer,
                        &mut next,
                        &mut wire,
                        &mut hits,
                    )
                },
                1
            );
            assert_eq!(
                v.render(l, count, &mut services(count), false, |scene, rows, _| {
                    assert_eq!(rows.count, count);
                    assert_eq!(scene.commands, &commands[..usize::from(wire.command_count)]);
                    assert_eq!(scene.refresh as u8, wire.refresh);
                    true
                }),
                Ok(Publication::Current)
            );
            let published = v.navigation.hits.unwrap();
            for y in 0..800 {
                assert_eq!(published.hit(30, y), hits.hit(30, y));
            }
            if touch == 1 {
                let Rect { x, y, h, .. } = published.first_row;
                assert!(h > 0);
                let tap = Input {
                    touch_x: x,
                    touch_y: y,
                    touch_flags: TOUCH_RELEASED,
                    ..Input::default()
                };
                assert_eq!(
                    v.input(tap, count),
                    InputResult::Activate {
                        index: 0,
                        haptic: true
                    }
                );
            }
        }
    }
}

fn released(button: u32) -> Input {
    Input {
        released: button,
        ..Input::default()
    }
}
fn pressed(button: u32) -> Input {
    Input {
        pressed: button,
        held: button,
        ..Input::default()
    }
}
fn paint(v: &mut Harness<Heap>) -> Result<Publication, Error> {
    v.render(layout(), 6, &mut services(6), false, |_, _, _| true)
}
#[test]
fn back_stale_view_and_resident_retry() {
    let (mut v, mut s) = visit(0, Group::Root);
    assert_eq!(v.input(pressed(BACK), 6), InputResult::Idle);
    assert_eq!(v.input(released(BACK), 6), InputResult::Back);
    assert_eq!(paint(&mut v), Ok(Publication::Current));
    assert_eq!(
        v.render(layout(), 6, &mut services(6), false, |_, _, nav| {
            assert!(nav.hits.is_some());
            assert_eq!(nav.input(pressed(NAV_NEXT), 6), InputResult::Repaint);
            true
        }),
        Ok(Publication::Stale)
    );
    assert_eq!(v.navigation.state.selected, 1);
    assert!(v.navigation.hits.is_none());
    assert_eq!(paint(&mut v), Ok(Publication::Current));
    assert_eq!(
        v.render(layout(), 6, &mut services(6), true, |_, _, _| false),
        Err(Error::StaleResource)
    );
    assert!(v.navigation.hits.is_none());
    assert_eq!(
        v.activate(1, &[Row::ReadOnly, Row::Toggle(0)], &mut s, None),
        Action::None
    );
    assert_eq!(v.input(Input::default(), 6), InputResult::Idle);
    assert_eq!(v.input(pressed(CONFIRM), 6), InputResult::Repaint);
    assert_eq!(v.input(pressed(CONFIRM), 6), InputResult::Idle);
    assert_eq!(paint(&mut v), Ok(Publication::Current));
    assert_eq!(v.input(released(CONFIRM), 6), InputResult::Idle);
    assert_eq!(
        v.input(released(CONFIRM), 6),
        InputResult::Activate {
            index: 1,
            haptic: false
        }
    );
    assert!(s.trace.is_empty());
    assert!(v
        .render(layout(), 6, &mut services(0), false, |_, _, _| panic!())
        .is_err());
    assert_eq!(v.input(released(BACK), 6), InputResult::Back);
}

fn choose(v: &mut Harness<Heap>, store: &mut Store, row: Row) -> Action {
    v.activate(0, &[row], store, None)
}

#[test]
fn immediate_edits_reselect_after_rebuild_and_bad_rows_do_nothing() {
    let (mut v, mut s) = visit(0, Group::Root);
    for row in [
        Row::Choice(Field::Ordinary, 0, 0),
        Row::ReadOnly,
        Row::Action(0),
        Row::Action(u8::MAX),
        Row::Group(Group::Front),
    ] {
        assert_eq!(choose(&mut v, &mut s, row), Action::None);
    }
    assert_eq!(v.activate(0, &[], &mut s, None), Action::None);
    assert_eq!(v.activate(1, &[Row::Toggle(0)], &mut s, None), Action::None);
    assert!(s.trace.is_empty());
    for (row, expected) in [
        (Row::Toggle(0), 1),
        (Row::Choice(Field::Ordinary, 1, 2), 0),
        (
            Row::Range {
                value: 254,
                min: 254,
                max: 2,
                step: 1,
            },
            255,
        ),
        (
            Row::Range {
                value: 2,
                min: 254,
                max: 2,
                step: 1,
            },
            254,
        ),
    ] {
        v.navigation.select(1, 2);
        assert_eq!(
            v.activate(1, &[Row::ReadOnly, row], &mut s, None),
            Action::Changed
        );
        assert_eq!(s.trace, [Set(1, expected), Timeout(0), Save, Rebuild]);
        assert_eq!(v.navigation.state.selected, 0);
        s.trace.clear();
    }
}

#[test]
fn picker_owns_back_until_close_and_only_an_accepted_value_resets_the_theme() {
    let (mut v, mut s) = visit(SECTION_DISPLAY, Group::Root);
    paint(&mut v).unwrap();
    let theme = Row::Choice(Field::Theme, 1, 3);
    for selection in [None, Some(3), Some(255)] {
        assert_eq!(choose(&mut v, &mut s, theme), Action::Picker(1));
        assert_eq!(v.input(released(BACK), 1), InputResult::Idle);
        assert_eq!(choose(&mut v, &mut s, Row::Toggle(0)), Action::None);
        assert_eq!(v.confirm(selection, None, &mut s), Action::None);
        assert_eq!(v.input(released(BACK), 1), InputResult::Back);
        assert!(v.navigation.hits.is_some());
        assert!(s.trace.is_empty());
    }
    assert_eq!(choose(&mut v, &mut s, theme), Action::Picker(1));
    assert_eq!(v.confirm(Some(2), None, &mut s), Action::Changed);
    assert_eq!(v.confirm(Some(0), None, &mut s), Action::None);
    assert_eq!(s.trace, [Set(0, 2), Timeout(0), Save, Rebuild, Theme]);
    assert!(v.navigation.hits.is_none());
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
            v.confirm(Some(new), None, &mut s);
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
        v.activate(0, &[choices(2)], &mut s, Some(&label)),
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
        paint(&mut v).unwrap();
        assert_eq!(choose(&mut v, &mut s, Row::UiFont), Action::UiFont);
        assert_eq!(v.confirm(Some(0), None, &mut s), action);
        assert_eq!(s.trace[0], Font(Vec::new()));
        assert_eq!(&s.trace[1..], expected);
        assert_eq!(
            v.navigation.hits.is_some(),
            matches!(outcome, FontResult::Unchanged)
        );
    }
}

#[test]
fn large_font_catalog_does_not_wrap_the_choice_to_default() {
    let (mut v, mut s) = visit(SECTION_DISPLAY, Group::Root);
    assert_eq!(choose(&mut v, &mut s, Row::UiFont), Action::UiFont);
    assert_eq!(
        v.visit.confirm(Some(256), Some(b"family"), &mut s),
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
fn language_from_projected_row_keeps_both_saves_before_rebuilding() {
    let (mut v, mut s) = visit(SECTION_GENERAL, Group::Root);
    let mut entries = Vec::new();
    v.project(core::iter::empty(), &Device::default(), |row| {
        entries.push(row)
    });
    let Entry::Action(child) = entries[0] else {
        panic!()
    };
    assert_eq!(child, ACTION_LANGUAGE);
    let mut current = xp_core::i18n::language_from_code(b"EN");
    for code in [b"AR", b"EN"] {
        let target = xp_core::i18n::language_from_code(code);
        assert_ne!(target, current);
        paint(&mut v).unwrap();
        let InputResult::Activate {
            index,
            haptic: false,
        } = v.input(released(CONFIRM), 1)
        else {
            panic!()
        };
        assert_eq!(
            v.activate(index, &[Row::Action(child)], &mut s, None),
            Action::Child(child)
        );
        // The language child owns the first save. Its return must still
        // commit the parent even when the selected value has already changed.
        let edit = actions::edit(LANGUAGE, target.into(), current);
        assert_eq!(edit.kind, SAVE_VALUE);
        current = edit.value as u8;
        s.set(0, Field::Ordinary, current);
        s.save();
        v.returned(None, &mut s);
        assert_eq!(s.trace, [Set(0, target), Save, Save, Rebuild]);
        s.trace.clear();
    }
}

#[test]
fn failed_growth_drops_hits_and_retries_the_requested_capacity() {
    let (mut visit, _) = visit(0, Group::Root);
    paint(&mut visit).unwrap();
    let mut large = layout();
    large.list.row_height = 14;
    let rows = 30;
    FAIL.with(|f| f.set(true));
    assert_eq!(
        visit.render(large, rows, &mut services(rows), false, |_, _, _| panic!()),
        Err(Error::Capacity)
    );
    assert_eq!(visit.commands.capacity(), 64);
    assert!(!visit.commands.present());
    assert!(visit.navigation.hits.is_none());
    assert_eq!(visit.input(Input::default(), rows), InputResult::Repaint);
    assert_eq!(
        visit.render(large, rows, &mut services(rows), false, |scene, _, _| {
            assert!(scene.commands.len() > 48);
            true
        }),
        Ok(Publication::Current)
    );
    assert!(visit.navigation.hits.is_some());
}

use crate::{
    runtime::next_capacity,
    scene::{Error, Scene},
    settings::{
        root::{Commands, Memory},
        view,
    },
};

struct Harness<M: Memory> {
    visit: Visit,
    commands: Commands<M>,
    navigation: Navigation,
}
impl<M: Memory> core::ops::Deref for Harness<M> {
    type Target = Visit;
    fn deref(&self) -> &Visit {
        &self.visit
    }
}
impl<M: Memory> core::ops::DerefMut for Harness<M> {
    fn deref_mut(&mut self) -> &mut Visit {
        &mut self.visit
    }
}

impl<M: Memory> Harness<M> {
    fn enter(raw: u8, group: Group, store: &mut Store) -> Option<Self> {
        let mut visit = Visit::new(raw, group)?;
        let mut commands = Commands::new();
        if !commands.reserve(48) {
            return None;
        }
        visit.enter(store);
        Some(Self {
            visit,
            commands,
            navigation: Navigation::default(),
        })
    }
    fn apply(&mut self, s: &mut Store) {
        if core::mem::take(&mut s.reset) {
            self.navigation.reset_ui();
        }
        if let Some((i, n)) = s.select.take() {
            self.navigation.select(i, n);
        }
    }
    fn activate(&mut self, i: u16, rows: &[Row], s: &mut Store, folder: Option<&[u8]>) -> Action {
        if !self.navigation.accepts(i) {
            return Action::None;
        }
        let action = self
            .visit
            .activate(i, rows.get(i as usize).copied(), s, folder);
        self.apply(s);
        action
    }
    fn confirm(&mut self, choice: Option<u8>, folder: Option<&[u8]>, s: &mut Store) -> Action {
        let action = self.visit.confirm(choice.map(usize::from), folder, s);
        self.apply(s);
        action
    }
    fn input(&mut self, input: Input, count: u16) -> InputResult {
        if self.visit.pending.is_some() {
            return InputResult::Idle;
        }
        self.navigation.input(input, count)
    }

    // Snapshot once, including across capacity retries. Only a successful
    // paint may replace the hit bank, even when layout itself succeeded.
    fn render<R: view::Resources>(
        &mut self,
        mut layout: view::Layout,
        count: u16,
        rows: &mut R,
        resident: bool,
        paint: impl FnOnce(&Scene<'_>, &mut R, &mut Navigation) -> bool,
    ) -> Result<Publication, Error> {
        layout.kind = SECTION;
        let nav = &mut self.navigation;
        let snapshot = nav.state;
        let mut next = snapshot;
        let mut hits = hits::Layout::default();
        let arena = &mut self.commands;
        let mut capacity = arena.capacity();
        let prepared = loop {
            if !arena.reserve(capacity) {
                break Err(Error::Capacity);
            }
            match view::prepare(
                &snapshot,
                &layout,
                rows,
                count,
                arena.slice(),
                &mut next,
                &mut hits,
            ) {
                Err(Error::Capacity) => match next_capacity(capacity, 48, 16, 128) {
                    Some(n) => capacity = n,
                    None => break Err(Error::Capacity),
                },
                result => break result,
            }
        };
        let prepared = prepared.inspect_err(|_| nav.reject(resident))?;
        let scene = Scene {
            commands: &arena.read()[..usize::from(prepared.command_count)],
            text: &[],
            interactions: &[],
            generation: 1,
            refresh: prepared.refresh,
        };
        if !paint(&scene, rows, nav) {
            nav.reject(resident);
            return Err(Error::StaleResource);
        }
        Ok(nav.publish(&next, snapshot.pending_scroll, hits))
    }
}
