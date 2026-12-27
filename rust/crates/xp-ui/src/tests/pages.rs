//! Exercise the actual view producers through Arena::finish, including screens
//! absent on button-only boards. Font measurements are fixed host fixtures.
use crate::{
    boot,
    home::{self, file, file_view, grid, library, library_view, resource::Text, rows, tabs, view},
    list,
    model::{ListState, Metrics},
    network,
    reader_chrome::{
        self, list as chrome,
        runtime::{ThemeFacts, ThemeMode},
        toolbar,
    },
    scene::{Arena, Command, Error, Interaction, Kind, Rect, Refresh, MAX_COMMAND_BYTES, MAX_HITS},
    settings::{protocol, view as settings},
    text_settings, theme, utility,
};

mod services;

struct Rows;
impl Metrics for Rows {
    fn width(&mut self, _: i32, _: &[u8], _: u8) -> i32 {
        60
    }
    fn line_height(&mut self, _: i32) -> i32 {
        20
    }
}
// The three list owners borrow different row types but use the same metrics.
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
rows!(
    settings,
    settings::Row {
        label: 1,
        enabled: 1,
        ..Default::default()
    }
);
rows!(
    rows,
    rows::Row {
        label: 1,
        ..Default::default()
    },
    fn position(&mut self, _: i32, _: u16, _: bool) -> Result<(), Error> {
        Ok(())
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
        let mut text = [0; crate::scene::MAX_TEXT_BYTES];
        let mut arena = Arena::new(&mut commands, &mut text, &mut hits).unwrap();
        build(&mut arena).unwrap();
        // finish validates every command and interaction before publication.
        arena.finish(Refresh::Fast, 1).unwrap();
    }

    fn library(
        &self,
        arena: &mut Arena<'_>,
        degraded: u8,
    ) -> Result<library_view::Feedback, Error> {
        let theme = self.theme;
        let touch = theme.touch;
        let layout = library_view::Layout {
            content: theme.safe,
            tabs: tabs::Layout {
                screen: theme.screen,
                safe: theme.safe,
                touch,
                height: theme.tab_height,
                gap: self.metrics.tab_spacing(),
                side: self.layout.side_padding,
                divider: self.metrics.header_underline_size().max(1),
                spacing: theme.spacing,
                full: self.metrics.tab_pill_full_slot().into(),
                radius: theme.row_radius,
                bold: theme.title_bold,
                ..Default::default()
            },
            theme,
            hints_height: self.layout.hints_height,
            corner: 0,
        };
        let state = library::State {
            degraded,
            ..Default::default()
        };
        let facts = library::Facts {
            touch,
            books: 1,
            count: 1,
            ..Default::default()
        };
        library_view::view(arena, &state, facts, &layout, &mut Rows)
    }

    fn home(&self, cover_grid: bool) {
        let m = self.metrics;
        let t = self.theme;
        let screen = t.screen;
        let state = home::HomeState::new(
            m.home_recent_books_count() as u8,
            cover_grid,
            true,
            true,
            false,
        );
        if cover_grid {
            let layout = grid::Layout {
                screen,
                safe: t.safe,
                space_sm: t.space_sm,
                space_lg: t.space_lg,
                header_side: t.header_padding,
                header_top: t.top_padding,
                header_height: t.header_height,
                tab_height: m.cover_grid_tab_bar_height(),
                touch: t.touch,
                body_bold: t.title_bold,
                ..Default::default()
            };
            self.check(|a| grid::view(a, state, &layout, &mut Rows));
        } else {
            let layout = view::Layout {
                screen,
                content: t.safe,
                safe: t.safe,
                top_padding: t.top_padding,
                header_height: t.header_height,
                home_top: m.home_top_padding(),
                tile_height: m.home_cover_tile_height(),
                cover_height: m.home_cover_height(),
                side_padding: self.layout.side_padding,
                spacing: t.spacing,
                menu_top: m.home_menu_top_offset(),
                menu_height: m.menu_row_height(),
                menu_gap: m.menu_spacing(),
                hints_height: self.layout.hints_height,
                scroll_width: m.scroll_bar_width(),
                scroll_offset: m.scroll_bar_right_offset(),
                theme: m.kind(),
                continue_in_menu: m.home_continue_reading_in_menu().into(),
                columns: 1,
                ..Default::default()
            };
            let mut prepared = view::Prepared {
                redraw_cover: true,
                ..Default::default()
            };
            view::Widths::default().prepare(state, layout, &mut prepared);
            self.check(|a| view::standard(a, state, &layout, &prepared, &mut Rows));
        }
    }

    fn lists(&self) {
        let theme = self.theme;
        let screen = theme.screen;
        let touch = theme.touch;
        let layout = self.layout;
        let state = ListState::new(0);
        for degraded in [1, 0] {
            self.check(|a| self.library(a, degraded));
        }
        for picker in [0, 1] {
            self.check(|a| {
                file_view::view(
                    a,
                    &file::State {
                        picker,
                        revealed: -1,
                        ..Default::default()
                    },
                    file::Facts {
                        touch,
                        count: 1,
                        root: 1,
                        ..Default::default()
                    },
                    &file_view::Layout {
                        theme,
                        hints_height: layout.hints_height,
                        side_padding: layout.side_padding,
                        replay_rows: 0,
                    },
                    b"/",
                    &mut Rows,
                )
            });
        }
        self.check(|a| list::view(a, state, layout.list, 1, 1));
        for kind in 0..=chrome::Screen::Panel as u8 {
            self.check(|a| {
                chrome::view(
                    a,
                    state,
                    chrome::Screen::from_byte(kind).unwrap(),
                    theme,
                    &mut Rows,
                    2,
                    16,
                    1,
                    -1,
                )
            });
        }
        for panel in [0, 1] {
            let model = toolbar::Model {
                panel,
                chapter_title: 1,
                page_info: 2,
                panel_title: 3,
                ..Default::default()
            };
            self.check(|a| toolbar::view(a, state, model, theme, &mut Rows, 2, 16, 1));
        }
        self.check(|a| {
            reader_chrome::footnote_view(
                a,
                screen,
                Rect {
                    x: 40,
                    y: 60,
                    w: 30,
                    h: 20,
                },
                0,
                0,
            )
        });
        for kind in protocol::ROOT..=protocol::TIMEZONE {
            self.check(|a| {
                settings::view(a, state, settings::Layout { kind, ..layout }, &mut Rows, 2)
            });
        }
        let m = self.metrics;
        let text = text_settings::view::Layout {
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
            let s = text_settings::State::new(tab, 0, 0, 2, 2, 0);
            self.check(|a| {
                text_settings::view::view(a, s, text, &mut Rows, s.count() as u16, 16, 1)
            });
        }
        for view in 0..=boot::view::XTC_PAGE {
            let l = boot::view::Layout {
                screen,
                view,
                line_height: 20,
                side_padding: layout.side_padding,
                top_padding: theme.top_padding,
                header_height: theme.header_height,
                spacing: theme.spacing,
                ..Default::default()
            };
            self.check(|a| boot::view::view(a, &l, &mut |_, _, _| 60));
        }
    }
}

#[test]
fn library_header_buttons_validate() {
    for (touch, degraded, mask) in [(0, 0, 2), (0, 1, 0), (1, 1, 1), (1, 0, 7)] {
        let pages = Pages::new(480, 800, touch, theme::Theme::installed(0));
        let mut commands = [Command::default(); 48];
        let mut hits = [Interaction::default(); 16];
        let mut arena = Arena::new(&mut commands, &mut [], &mut hits).unwrap();
        pages.library(&mut arena, degraded).unwrap();
        let result = arena.finish(Refresh::Fast, 1).map(|s| s.commands.len());
        let header = commands[1];
        assert_eq!(
            (header.kind, header.resource, header.style),
            (Kind::Page as u8, library_view::HEADER, mask)
        );
        assert!(
            result.is_ok(),
            "touch={touch} degraded={degraded} header={header:?} validation={result:?}"
        );
    }
}

#[test]
fn every_page_validates_with_and_without_touch() {
    // Portrait panel families in BoardConfig.h. Cover Grid uses Lyra chrome.
    for (w, h) in [(528, 792), (480, 800), (540, 960), (552, 768), (400, 600)] {
        for touch in [0, 1] {
            for stored in 0..=4 {
                let (metrics, grid) = theme::installation(stored, true).unwrap();
                let pages = Pages::new(w, h, touch, metrics);
                pages.home(grid);
                pages.lists();
                pages.dialogs();
                pages.services();
            }
        }
    }
}

impl view::Texts for Rows {
    fn progress(&self, _: i32, _: i16) -> Option<i32> {
        Some(50)
    }
    fn width(&mut self, _: Text, _: i32, _: bool) -> Result<i16, Error> {
        Ok(60)
    }
    fn line(&mut self, _: i32) -> Result<i16, Error> {
        Ok(20)
    }
    fn empty(&mut self, _: Text) -> bool {
        false
    }
    fn wrap(&mut self, _: Text, _: i32, _: i16, _: u8, _: bool) -> Result<view::Lines, Error> {
        Ok(view::Lines {
            book: 0,
            count: 1,
            max_width: 60,
        })
    }
    fn truncate(&mut self, h: Text, _: i32, _: i16, _: bool) -> Result<Text, Error> {
        Ok(h)
    }
}
impl grid::Texts for Rows {
    fn width(&mut self, _: Text, _: i32) -> Result<i16, Error> {
        Ok(60)
    }
    fn line(&mut self, _: i32) -> Result<i16, Error> {
        Ok(20)
    }
    fn height(&mut self, _: Text, _: i32, _: i16, _: u8) -> Result<i16, Error> {
        Ok(20)
    }
    fn empty(&mut self, _: Text) -> bool {
        false
    }
}
