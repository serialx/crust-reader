#![forbid(unsafe_code)]
//! Text Settings uses the same four lists from the reader and from Settings.
//! A tab remembers its viewport while another tab is active.
pub trait Tab: Copy + Default {
    fn new(selected: i32) -> Self;
    fn selected(&self) -> i32;
    fn focus(&mut self, row: i32);
    fn follow(&mut self);
    fn select(&mut self, row: i32);
    fn page(&self) -> i32;
    fn scroll(&mut self, delta: i32);
    fn publish(&mut self, next: &Self, scroll: i32);
}

#[derive(Default, Clone, Copy)]
pub struct Key {
    pub pressed: bool,
    pub released: bool,
    pub held: bool,
}

pub enum Tap {
    Tab(u8),
    Row(i32),
}

#[derive(Default)]
pub struct Input {
    pub back: bool,
    pub confirm: bool,
    pub tap: Option<Tap>,
    pub page: i8,
    pub next: Key,
    pub previous: Key,
    pub now_ms: u32,
    pub held_ms: u32,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Action {
    Stay,
    Redraw,
    Back,
    Open { row: i32, redraw: bool },
}

impl Action {
    pub fn redraw(&self) -> bool {
        matches!(self, Self::Redraw | Self::Open { redraw: true, .. })
    }
}

pub const LINE_SPACINGS: u8 = 7;
pub const PUBLISHER: u8 = 8;
pub const FAMILY: u8 = 4;
pub const SIZE: u8 = 5;
pub const SAVE: u8 = 6;
pub const OPTIONS: u8 = 7;
#[repr(u8)]
#[derive(Clone, Copy)]
pub enum Field {
    Line,
    Word,
    Character,
    ParagraphGap,
    Indent,
    Alignment,
    Margin,
    Focus,
    Hyphenation,
    Embedded,
    Antialiasing,
}
#[derive(Clone, Copy, Default)]
pub struct Values {
    pub fields: [u8; 11],
}
#[derive(Clone, Copy, Default)]
pub struct Edit {
    pub value: i32,
    pub kind: u8,
    pub field: u8,
    pub count: u8,
    pub selected: u8,
}
#[derive(Clone, Copy, Default)]
pub struct State<T> {
    pub tabs: [T; 4],
    pub last_repeat: u32,
    pub font_count: u16,
    pub size_count: u16,
    pub family: i32,
    pub size: i32,
    pub tab: u8,
    pub started_on_tabs: u8,
    pub language: u8,
    pub publisher_enabled: u8,
}
impl<T: Tab> State<T> {
    pub fn valid(&self) -> bool {
        self.tab < 4
            && self.font_count > 0
            && self.size_count > 0
            && self
                .tabs
                .iter()
                .all(|n| (0..=65536).contains(&n.selected()))
    }
    pub fn new(tab: u8, family: i32, size: i32, fonts: u16, sizes: u16, language: u8) -> Self {
        let mut s = Self {
            tabs: [T::new(1); 4],
            font_count: fonts,
            size_count: sizes,
            family,
            size,
            tab: tab.min(3),
            language,
            ..Self::default()
        };
        s.tabs[0].focus(family + 1);
        s.tabs[1].focus(size + 1);
        s.tabs[usize::from(s.tab)].focus(0);
        s
    }
    pub fn count(&self) -> i32 {
        match self.tab {
            0 => i32::from(self.font_count),
            1 => i32::from(self.size_count),
            2 => 7,
            3 => 4 + i32::from(self.publisher_enabled != 0),
            _ => 0,
        }
    }

    fn switch(&mut self, direction: i32) {
        let focused = self.tabs[usize::from(self.tab)].selected() == 0;
        self.tab = (i32::from(self.tab) + direction + 4).rem_euclid(4) as u8;
        let tab = &mut self.tabs[usize::from(self.tab)];
        if focused {
            tab.focus(0);
        }
        tab.follow();
    }

    pub fn update(&mut self, input: Input) -> Action {
        if !self.valid() {
            return Action::Stay;
        }
        if input.back {
            return Action::Back;
        }
        let index = usize::from(self.tab);
        if input.confirm {
            let ring = self.tabs[index].selected();
            if ring == 0 {
                self.switch(1);
                return Action::Redraw;
            }
            return Action::Open {
                row: ring - 1,
                redraw: false,
            };
        }
        match input.tap {
            Some(Tap::Tab(tab)) if tab < 4 => {
                if self.tab != tab {
                    self.tab = tab;
                    self.tabs[usize::from(tab)].select(0);
                }
                return Action::Redraw;
            }
            Some(Tap::Row(row)) if (0..self.count()).contains(&row) => {
                self.tabs[index].focus(row + 1);
                return Action::Open { row, redraw: true };
            }
            _ => {}
        }
        if matches!(input.page, 1 | -1) {
            let tab = &mut self.tabs[index];
            tab.scroll(i32::from(input.page) * tab.page());
            return Action::Redraw;
        }
        let mut action = Action::Stay;
        if input.next.pressed || input.previous.pressed {
            self.started_on_tabs = u8::from(self.tabs[index].selected() == 0);
        }
        let count = self.count() + 1;
        let keys = [(input.next, 1), (input.previous, -1)];
        for (key, direction) in keys {
            if key.pressed {
                let tab = &mut self.tabs[index];
                tab.select((tab.selected() + count + direction).rem_euclid(count));
                action = Action::Redraw;
            }
        }
        for (key, direction) in keys {
            if key.pressed || key.released {
                self.last_repeat = 0;
            } else if key.held
                && input.held_ms > 500
                && input.now_ms.wrapping_sub(self.last_repeat) > 500
            {
                let count = self.count();
                let tab = &mut self.tabs[usize::from(self.tab)];
                if self.started_on_tabs != 0 {
                    tab.focus(0);
                } else if tab.selected() == 0 && count > 0 {
                    tab.focus(1);
                }
                self.switch(direction);
                self.last_repeat = input.now_ms;
                action = Action::Redraw;
            }
        }
        action
    }
    pub fn publish(&mut self, next: &Self, scroll: i32) {
        if next.tab < 4 {
            let i = usize::from(next.tab);
            self.tabs[i].publish(&next.tabs[i], scroll);
        }
    }
    pub fn edit(&self, row: i32, values: Values) -> Edit {
        if !self.valid() || !(0..self.count()).contains(&row) {
            return Edit::default();
        }
        if self.tab < 2 {
            return if row
                == if self.tab == 0 {
                    self.family
                } else {
                    self.size
                } {
                Edit::default()
            } else {
                Edit {
                    kind: if self.tab == 0 { FAMILY } else { SIZE },
                    value: row,
                    ..Edit::default()
                }
            };
        }
        if self.tab == 3 && row == 4 {
            return Edit {
                kind: PUBLISHER,
                ..Edit::default()
            };
        }
        let field = if self.tab == 2 {
            row as u8
        } else {
            row as u8 + Field::Focus as u8
        };
        let value = values.fields[usize::from(field)];
        if field == Field::ParagraphGap as u8 || field >= Field::Focus as u8 {
            return Edit {
                kind: SAVE,
                field,
                value: i32::from(value == 0),
                ..Edit::default()
            };
        }
        let (count, selected) = match field {
            0 => (LINE_SPACINGS, value),
            1 => (7, (value.clamp(50, 200) - 50) / 25),
            2 => (5, value),
            4 => (6, value),
            5 => (5, value),
            6 => (8, (value.clamp(5, 40) - 5) / 5),
            _ => return Edit::default(),
        };
        Edit {
            kind: OPTIONS,
            field,
            count,
            selected: if selected < count { selected } else { 0 },
            ..Edit::default()
        }
    }
}
pub fn choice(field: u8, index: u8) -> u8 {
    match field {
        1 => 50 + index.min(6) * 25,
        6 => 5 + index.min(7) * 5,
        _ => index,
    }
}

use crate::{
    store::values::{at, Field as Slot},
    Settings,
};
// In the order of Field. The platform checks every offset at build time.
const TEXT_FIELDS: [Slot; 11] = [
    at::lineSpacing,
    at::wordSpacing,
    at::characterSpacing,
    at::extraParagraphSpacing,
    at::paragraphIndentSpaces,
    at::paragraphAlignment,
    at::screenMargin,
    at::focusReadingEnabled,
    at::hyphenationEnabled,
    at::embeddedStyle,
    at::textAntiAliasing,
];

pub struct Fields<'a>(pub Settings<'a>);
impl Fields<'_> {
    pub fn sample(&self) -> Values {
        Values {
            fields: TEXT_FIELDS.map(|at| self.0.get(at)),
        }
    }
    pub fn family<'a>(&self, buf: &'a mut [u8; 32]) -> &'a [u8] {
        self.0.copy_name(at::sdFontFamilyName, buf);
        crate::store::values::text(buf)
    }
    pub fn commit(&self, edit: Edit, selected: u8, save: impl FnOnce()) {
        match edit.kind {
            FAMILY | SIZE => {}
            PUBLISHER => self.0.set(at::publisherFonts, selected),
            SAVE => self
                .0
                .set(TEXT_FIELDS[usize::from(edit.field)], edit.value as u8),
            OPTIONS => self.0.set(
                TEXT_FIELDS[usize::from(edit.field)],
                choice(edit.field, selected),
            ),
            _ => return,
        }
        save();
    }
}
