#![forbid(unsafe_code)]
use crust_app::{
    settings::text::{Action, Values, PUBLISHER, SAVE},
    settings_widgets::{
        labels::{self, Label},
        text_input, text_view, Text as State,
    },
};
use xp_ui::{
    list,
    model::*,
    network,
    reader_chrome::{
        list as chrome,
        runtime::{ThemeFacts, ThemeMode},
    },
    scene::{Arena, Command, Error, Interaction, Rect, Refresh, MAX_COMMAND_BYTES, MAX_HITS},
    settings::view as settings,
    theme,
};
struct Rows;
macro_rules! rows {
    ($module:ident, $row:expr $(, $extra:item)?) => {
        impl $module::Resources for Rows {
            $($extra)?
            fn window(&mut self, _: u16, _: u16) -> Result<(), Error> {
                Ok(())
            }
            fn row(&mut self, _: u16) -> Result<$module::Row, Error> {
                Ok($row)
            }
            fn width(&mut self, _: u32, _: i32, _: u8) -> Result<i32, Error> {
                Ok(60)
            }
            fn height(&mut self, _: u32, _: i32, _: u8, _: u8, _: i16) -> Result<i32, Error> {
                Ok(20)
            }
            fn line(&mut self, _: i32) -> Result<i32, Error> {
                Ok(20)
            }
        }
    };
}
rows!(
    chrome,
    chrome::Row {
        label: 1,
        subtitle: 2,
        ..Default::default()
    }
);
struct Pages {
    metrics: theme::Theme,
    theme: chrome::Theme,
    layout: settings::Layout,
}

impl Pages {
    fn new(w: i16, h: i16, touch: u8, metrics: theme::Theme) -> Self {
        let screen = Rect { x: 0, y: 0, w, h };
        let mut list = list::Style {
            screen,
            area: screen,
            min_touch: 44,
            ..Default::default()
        };
        network::style_list(&mut list, metrics);
        let mut theme = chrome::Theme {
            screen,
            safe: screen,
            touch,
            top_padding: metrics.top_padding(),
            header_height: metrics.header_height(),
            spacing: metrics.vertical_spacing(),
            tab_height: metrics.tab_bar_height(),
            header_padding: metrics.header_side_padding(),
            row_min: list.row_height,
            row_gap: list.row_gap,
            row_inset: list.inset,
            row_padding: list.padding,
            scroll_width: list.scroll_width,
            row_radius: list.radius,
            selection: list.selection,
            scroll_left: list.scroll_left,
            title_bold: metrics.list_title_bold().into(),
            control_radius: metrics.control_radius() as u8,
            sheet_radius: metrics.sheet_radius() as u8,
            ..Default::default()
        };
        ThemeFacts {
            body_line_height: 20,
            ..Default::default()
        }
        .compose(&mut theme, ThemeMode::List)
        .unwrap();
        let layout = settings::Layout {
            list,
            safe: screen,
            touch,
            top_padding: theme.top_padding,
            header_height: theme.header_height,
            hints_height: metrics.button_hints_height(false),
            spacing: theme.spacing,
            tab_height: theme.tab_height,
            side_padding: metrics.content_side_padding(),
            ..Default::default()
        };
        Self {
            metrics,
            theme,
            layout,
        }
    }

    #[track_caller]
    fn check<T>(&self, build: impl FnOnce(&mut Arena<'_>) -> Result<T, Error>) {
        let mut commands = [Command::default(); MAX_COMMAND_BYTES / size_of::<Command>()];
        let mut hits = [Interaction::default(); MAX_HITS];
        let mut text = [0; xp_ui::scene::MAX_TEXT_BYTES];
        let mut arena = Arena::new(&mut commands, &mut text, &mut hits).unwrap();
        build(&mut arena).unwrap();
        // finish validates every command and interaction before publication.
        arena.finish(Refresh::Fast, 1).unwrap();
    }

    fn text(&self) {
        let theme = self.theme;
        let screen = theme.screen;
        let layout = self.layout;
        let m = self.metrics;
        let text = text_view::Layout {
            theme,
            bezel: screen,
            preview_percent: m.preview_height_percent(),
            preview_padding: m.preview_padding(),
            side_padding: layout.side_padding,
            tab_spacing: m.tab_spacing(),
            underline: m.header_underline_size(),
            full_slot: m.tab_pill_full_slot().into(),
            reserved: 0,
        };
        for tab in 0..4 {
            let s = State::new(tab, 0, 0, 2, 2, 0);
            let mut active = s.tabs[usize::from(tab)];
            self.check(|a| text_view::view(a, &s, text, &mut Rows, &mut active, 16, 1));
        }
    }
}
#[test]
fn all_text_tabs_validate_with_and_without_touch() {
    // Portrait panel families in BoardConfig.h. Cover Grid uses Lyra chrome.
    for (w, h) in [(528, 792), (480, 800), (540, 960), (552, 768), (400, 600)] {
        for touch in [0, 1] {
            for stored in 0..=4 {
                let (metrics, _) = theme::installation(stored, true).unwrap();
                let pages = Pages::new(w, h, touch, metrics);
                pages.text();
            }
        }
    }
}

#[test]
fn labels_select_translation_ids_or_bounded_numbers() {
    let mut bytes = [0; 16];
    assert_eq!(
        labels::label(0, 0, 0, &mut bytes),
        Label::Message(xp_ui::settings::ids::STR_FONT)
    );
    assert_eq!(labels::label(3, 1, 125, &mut bytes), Label::Number);
    assert_eq!(&bytes[..5], b"125%\0");
    assert_eq!(labels::label(3, 1, 125, &mut []), Label::Missing);
}
#[test]
fn invalid_state_cannot_activate_a_row() {
    let mut s = State::new(0, 0, 0, 1, 1, 0);
    s.tabs[0].0.selected = i32::MAX;
    assert_eq!(
        text_input(
            &mut s,
            &Input {
                pressed: NAV_NEXT,
                ..Default::default()
            }
        ),
        Action::Stay
    );
}
#[test]
fn touch_release_and_swipe_use_published_viewport() {
    let mut s = State::new(0, 0, 0, 10, 5, 0);
    let touch = Input {
        touch_flags: TOUCH_PRESSED,
        action: 1,
        value: 2,
        ..Default::default()
    };
    assert_eq!(text_input(&mut s, &touch), Action::Stay);
    assert_eq!(
        text_input(
            &mut s,
            &Input {
                touch_flags: TOUCH_RELEASED,
                ..touch
            }
        ),
        Action::Open {
            row: 2,
            redraw: true
        }
    );
    assert_eq!(s.tabs[0].0.selected, 3);
    s.tabs[0].0.drawn = 4;
    assert_eq!(
        text_input(
            &mut s,
            &Input {
                swipe: SWIPE_UP,
                ..Default::default()
            }
        ),
        Action::Redraw
    );
    assert_eq!(s.tabs[0].0.pending_scroll, 4);
    assert_eq!(s.tabs[0].0.selected, 3);
    text_input(
        &mut s,
        &Input {
            touch_flags: TOUCH_RELEASED,
            action: 2,
            value: 3,
            ..Default::default()
        },
    );
    assert_eq!(s.tab, 3);
    assert_eq!(s.tabs[3].0.selected, 0);
}

#[test]
fn publisher_picker_only_on_vector_boards() {
    let mut state = State::new(3, 0, 0, 1, 1, 0);
    assert_eq!(state.count(), 4);
    assert_eq!(state.edit(4, Values::default()).kind, 0);
    state.publisher_enabled = 1;
    assert_eq!(state.count(), 5);
    assert_eq!(state.edit(4, Values::default()).kind, PUBLISHER);
    assert_eq!(state.edit(3, Values::default()).kind, SAVE);
}
