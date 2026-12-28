#![forbid(unsafe_code)]
// Three device profiles, four rotations and three sets of SDK theme metrics.
// Each line stores the layout inputs and an FNV-1a checksum of 24 ordered
// lists of clipped text rectangles, weights and viewport feedback.
use crust_app::settings_widgets::{
    text_view::{view, Layout, TAB_BASE},
    Text,
};
use xp_ui::{
    reader_chrome::list::{Resources, Row, Theme},
    scene::{Arena, Command, Error, Interaction, Kind, Rect, Refresh},
};

fn layout(s: &str) -> Layout {
    let mut words = s.split_whitespace().map(|n| n.parse::<i16>().unwrap());
    let mut n = || words.next().unwrap();
    let screen = Rect {
        x: 0,
        y: 0,
        w: n(),
        h: n(),
    };
    let safe = Rect {
        x: n(),
        y: n(),
        w: n(),
        h: n(),
    };
    let theme = Theme {
        screen,
        safe,
        body_font: n().into(),
        small_font: n().into(),
        row_min: n(),
        row_gap: n(),
        row_inset: n(),
        row_padding: n(),
        scroll_width: n(),
        top_padding: n(),
        header_height: n(),
        spacing: n(),
        tab_height: n(),
        row_radius: n() as u8,
        selection: n() as u8,
        scroll_left: n() as u8,
        touch: n() as u8,
        orientation: n() as u8,
        title_bold: n() as u8,
        ..Theme::default()
    };
    Layout {
        theme,
        bezel: Rect {
            x: n(),
            y: n(),
            w: n(),
            h: n(),
        },
        preview_percent: n(),
        preview_padding: n(),
        side_padding: n(),
        tab_spacing: n(),
        underline: n(),
        full_slot: n() as u8,
        reserved: 0,
    }
}
struct Metrics {
    toggle: bool,
    checked: u8,
}
impl Resources for Metrics {
    fn window(&mut self, _: u16, _: u16) -> Result<(), Error> {
        Ok(())
    }
    fn row(&mut self, i: u16) -> Result<Row, Error> {
        let label = u32::from(i) * 4 + 1;
        Ok(Row {
            label,
            value: if self.toggle { 0 } else { label + 2 },
            toggle: self.toggle as u8,
            checked: self.checked,
            ..Row::default()
        })
    }
    fn width(&mut self, h: u32, font: i32, _: u8) -> Result<i32, Error> {
        let position = if h >= TAB_BASE {
            (h - TAB_BASE) as usize
        } else if h % 4 == 3 {
            5
        } else if self.toggle {
            6
        } else {
            4
        };
        Ok([
            [44, 36, 65, 46, 211, 82, 243],
            [52, 43, 77, 55, 254, 97, 292],
        ][font as usize][position])
    }
    fn height(&mut self, _: u32, font: i32, _: u8, _: u8, _: i16) -> Result<i32, Error> {
        self.line(font)
    }
    fn line(&mut self, font: i32) -> Result<i32, Error> {
        Ok([24, 29][font as usize])
    }
}
fn render(l: Layout, tab: u8, focus: i32, checked: u8) -> Vec<i32> {
    let mut state = Text::new(tab, 0, 0, 20, 20, 0);
    let mut active = state.tabs[usize::from(tab)];
    active.0.selected = focus;
    state.tabs[usize::from(tab)] = active;
    let mut metrics = Metrics {
        toggle: tab == 3,
        checked,
    };
    let mut hits = [Interaction::default(); 64];
    let mut short = [Command::default(); 1];
    let mut arena = Arena::new(&mut short, &mut [], &mut hits).unwrap();
    assert!(view(&mut arena, &state, l, &mut metrics, &mut active, 64, 1).is_err());
    assert_eq!(active.0.selected, focus);
    for _ in 0..9 {
        let mut commands = [Command::default(); 128];
        let mut arena = Arena::new(&mut commands, &mut [], &mut hits).unwrap();
        view(&mut arena, &state, l, &mut metrics, &mut active, 64, 1).unwrap();
        if active.0.follow != 0 {
            continue;
        }
        let scene = arena.finish(Refresh::Fast, 1).unwrap();
        let mut out = vec![
            i32::from(tab),
            focus,
            i32::from(checked),
            active.0.top,
            active.0.drawn,
        ];
        let mut clips = vec![l.theme.screen];
        let mut tabs = 0;
        for c in scene.commands {
            let r = c.rect;
            if c.kind == Kind::Clip as u8 {
                clips.push(r);
            }
            if c.kind == Kind::Pop as u8 {
                clips.pop().unwrap();
            }
            if c.kind != Kind::TextHandle as u8 {
                continue;
            }
            if tabs < 4 {
                assert_eq!(c.resource, TAB_BASE + tabs);
                tabs += 1;
            }
            let clip = *clips.last().unwrap();
            let x = r.x.max(clip.x);
            let y = r.y.max(clip.y);
            let w = ((r.x + r.w).min(clip.x + clip.w) - x).max(0);
            let h = ((r.y + r.h).min(clip.y + clip.h) - y).max(0);
            out.extend([x, y, w, h, (c.style & 1) as i16].map(i32::from));
        }
        assert_eq!(clips.len(), 1);
        return out;
    }
    panic!("unsettled viewport")
}

#[test]
fn text_settings_sdk_geometry() {
    let mut runs = 0;
    for (i, line) in include_str!("settings_geometry.txt").lines().enumerate() {
        let (input, expected) = line.rsplit_once(' ').unwrap();
        let l = layout(input);
        let mut hash = 0xcbf29ce484222325u64;
        for tab in 0..4 {
            for focus in [0, 1, 3] {
                for checked in 0..2 {
                    let values = render(l, tab, focus, checked);
                    for byte in values.iter().flat_map(|n| n.to_le_bytes()) {
                        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
                    }
                    runs += 1;
                }
            }
        }
        assert_eq!(
            hash,
            u64::from_str_radix(expected, 16).unwrap(),
            "layout {i}"
        );
    }
    assert_eq!(runs, 864);
}

#[test]
fn preview_key_tracks_indent() {
    use xp_ui::text_settings::preview::Key;
    let off = Key::default();
    for indent in [5, 2] {
        assert!(off != Key { indent, ..off });
    }
}
