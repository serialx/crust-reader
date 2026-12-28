use super::*;
use crate::{
    reader::percent::{Controls, Keypad, KEYS},
    scene::{Arena, Command, Error, Kind, Rect, Refresh, TruncatingArena},
};

struct Font;
impl Metrics for Font {
    fn width(&mut self, _: i32, _: &[u8], _: u8) -> i32 {
        unreachable!()
    }

    fn line_height(&mut self, _: i32) -> i32 {
        30
    }
}
impl Texts for Font {
    fn present(&self, _: u32) -> Result<bool, Error> {
        Ok(true)
    }

    fn height(&self, handle: u32, _: i32, _: i16, _: u8, _: u8) -> Result<i16, Error> {
        Ok(if handle == READOUT { 46 } else { 30 })
    }
}

fn rect(x: i16, y: i16, w: i16, h: i16) -> Rect {
    Rect { x, y, w, h }
}

// CrossPoint 2.1.0 UITheme.cpp:103-132 rotates the 40px hints around
// the X3 bezel (TRBL 9/3/3/3). The last case has touch and no hints.
// OptionPopup.h:246-272 takes 3/4 width. The keypad keeps the slider
// width on buttons (EpubReaderPercentSelectionActivity.cpp:219-244).
fn cases() -> impl Iterator<Item = (Layout, Rect, Rect)> {
    [
        (0, 528, 792, [9, 3, 3, 3], (68, 259, 391), (66, 165, 396)),
        (1, 792, 528, [3, 9, 3, 3], (135, 144, 555), (99, 50, 594)),
        (2, 528, 792, [3, 3, 9, 3], (68, 293, 391), (66, 199, 396)),
        (3, 792, 528, [3, 3, 3, 9], (101, 144, 555), (99, 50, 594)),
        (0, 480, 800, [24, 8, 16, 8], (66, 284, 348), (66, 190, 348)),
    ]
    .into_iter()
    .map(
        |(
            screen_orientation,
            width,
            height,
            [top, right, bottom, left],
            (x, y, w),
            (kx, ky, kw),
        )| {
            let touch = width == 480;
            let layout = Facts {
                width,
                height,
                top,
                right,
                bottom,
                left,
                metrics: Layout {
                    screen_orientation,
                    touch: touch.into(),
                    hints_height: if touch { 0 } else { 40 },
                    popup_padding: 20,
                    popup_gap: 8,
                    popup_side_margin: 20,
                    selection_padding: 12,
                    ..Layout::default()
                },
                ..Facts::default()
            }
            .compose(30);
            // SDK option-dialog.h:78-104. Padding 40, title and headline
            // each add a gap. Two 54px buttons or 287px of keypad plus gap.
            (layout, rect(x, y, w, 240), rect(kx, ky, kw, 427))
        },
    )
}

#[test]
fn confirmation_rows() {
    for (layout, card, _) in cases() {
        let mut commands = [Command::default(); 10];
        let mut hits = [Interaction::default(); 3];
        let mut arena = Arena::new(&mut commands, &mut [], &mut hits).unwrap();
        let state = State {
            kind: Screen::Confirmation as u8,
            ..Default::default()
        };
        view(
            &mut arena,
            &state,
            &layout,
            &mut Font,
            &Font,
            Feedback::default(),
        )
        .unwrap();
        let scene = arena.finish(Refresh::Fast, 1).unwrap();
        let mut fills = scene.commands.iter().filter(|c| c.kind == Kind::Fill as u8);
        assert_eq!(fills.next().unwrap().rect, card);
        assert_eq!(scene.interactions[0].rect, card);
        for i in 0..2 {
            let row = rect(card.x + 20, card.y + 104 + i * 62, card.w - 40, 54);
            assert_eq!(fills.next().unwrap().rect, row);
            let hit = scene.interactions[1 + i as usize];
            assert_eq!((hit.rect, hit.action, hit.value), (row, OPTION, i.into()));
        }
        assert!(fills.next().is_none());
    }
}

#[test]
fn keypad_content_band() {
    for (layout, _, card) in cases() {
        let mut commands = [Command::default(); 48];
        let mut hits = Controls::default();
        let mut arena = TruncatingArena::with_hit_sink(&mut commands, &mut hits).unwrap();
        let state = State {
            kind: Screen::Interval as u8,
            ..Default::default()
        };
        interval_view(
            &mut arena,
            &state,
            &layout,
            &mut Font,
            &Font,
            Some(Keypad::default()),
        )
        .unwrap();
        let scene = arena.finish(Refresh::Fast, 1).unwrap();
        let mut fills = scene
            .commands
            .iter()
            .filter(|c| c.kind == Kind::Fill as u8)
            .map(|c| c.rect)
            .collect::<std::vec::Vec<_>>()
            .into_iter();
        assert_eq!(fills.next().unwrap(), card);
        assert_eq!(hits.as_slice()[0].rect, card);
        assert_eq!(
            hits.as_slice().len(),
            if layout.touch != 0 { 13 } else { 1 }
        );
        // SDK option-dialog.h:164-173 anchors 4*68 + 3*5 pixels at bottom - 20.
        let width = (card.w - 40 - 2 * 5) / 3;
        for (i, value) in KEYS.into_iter().enumerate() {
            let x = card.x + 20 + i as i16 % 3 * (width + 5);
            let y = card.y + 120 + i as i16 / 3 * 73;
            let key = rect(x, y, width, 68);
            assert_eq!(fills.next().unwrap(), key);
            if layout.touch != 0 {
                let hit = hits.as_slice()[1 + i];
                assert_eq!((hit.rect, hit.action, hit.value), (key, KEYPAD, value));
            }
        }
        assert!(fills.next().is_none());
    }
}

#[test]
fn short_confirmation_follows_selected_option() {
    let (mut layout, _, _) = cases().next().unwrap();
    // At 279px, subtracting two 20px margins leaves one pixel too little
    // for both rows. Only the selected option gets a hit.
    layout.safe.h = 279 + layout.hints_height;
    for selected in [0, 1] {
        let mut commands = [Command::default(); 10];
        let mut hits = [Interaction::default(); 3];
        let mut arena = Arena::new(&mut commands, &mut [], &mut hits).unwrap();
        let state = State {
            kind: Screen::Confirmation as u8,
            selected,
            ..Default::default()
        };
        view(
            &mut arena,
            &state,
            &layout,
            &mut Font,
            &Font,
            Feedback::default(),
        )
        .unwrap();
        let scene = arena.finish(Refresh::Fast, 1).unwrap();
        assert_eq!(scene.interactions.len(), 2);
        assert_eq!(scene.interactions[0].rect, rect(68, 59, 391, 178));
        let option = scene.interactions[1];
        assert_eq!(
            (option.rect, option.value),
            (rect(88, 163, 351, 54), selected.into())
        );
    }
}

#[test]
fn hub_options() {
    use crate::catalog::{ffi::Services, state, view};
    use core::ffi::{c_char, c_void};

    extern "C" fn title(_: *mut c_void, _: u32) -> *const c_char {
        c"Hub".as_ptr()
    }
    extern "C" fn height(_: *mut c_void, _: *const c_char, _: i32, _: u8, _: u8, _: i16) -> i32 {
        30
    }
    extern "C" fn line(_: *mut c_void, _: i32) -> i32 {
        30
    }
    let services = Services {
        context: core::ptr::null_mut(),
        row: None,
        text: Some(title),
        width: None,
        height: Some(height),
        line: Some(line),
        count: 0,
        reserved: 0,
    };
    let mut state = state::State::new(state::PLUGINS, -1, 0);
    state.popup = 3;
    for (layout, confirmation, _) in cases() {
        let mut hub = view::Layout {
            safe: option_area(layout.safe, layout.hints_height, layout.screen_orientation),
            popup_gap: 8,
            popup_padding: 20,
            popup_side_margin: 20,
            selection_padding: 12,
            ..Default::default()
        };
        hub.list.screen = layout.screen;
        hub.list.area = layout.safe;
        let mut commands = [Command::default(); 12];
        let mut hits = [Interaction::default(); 4];
        let mut arena = Arena::new(&mut commands, &mut [], &mut hits).unwrap();
        view::view(&mut arena, state, hub, services).unwrap();
        let scene = arena.finish(Refresh::Fast, 1).unwrap();
        let mut fills = scene.commands.iter().filter(|c| c.kind == Kind::Fill as u8);
        // A third 54+8 row replaces the 30+8 headline. Centre the extra 24px.
        let card = Rect {
            y: confirmation.y - 12,
            h: 264,
            ..confirmation
        };
        assert_eq!(fills.next().unwrap().rect, card);
        assert_eq!(scene.interactions[0].rect, card);
        for i in 0..3 {
            let row = rect(card.x + 20, card.y + 66 + i * 62, card.w - 40, 54);
            assert_eq!(fills.next().unwrap().rect, row);
            let hit = scene.interactions[1 + i as usize];
            assert_eq!(
                (hit.rect, hit.action, hit.value),
                (row, state::HUB_OPTION.into(), i.into())
            );
        }
        assert!(fills.next().is_none());
    }
}
