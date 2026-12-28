#![forbid(unsafe_code)]
//! Resolve shared list input once and keep the original published viewport.
use crate::settings::text::{self, Key, Tap};
use xp_ui::model::{self, Input, ListState};

#[derive(Clone, Copy, Default)]
pub struct Tab(pub ListState);

pub type Text = text::State<Tab>;

impl text::Tab for Tab {
    fn new(selected: i32) -> Self {
        Self(ListState::new(selected))
    }
    fn selected(&self) -> i32 {
        self.0.selected
    }
    fn focus(&mut self, row: i32) {
        self.0.selected = row;
    }
    fn follow(&mut self) {
        self.0.follow = 1;
        self.0.navigation_revision = self.0.navigation_revision.wrapping_add(1);
    }
    fn select(&mut self, row: i32) {
        self.0.select(row);
    }
    fn page(&self) -> i32 {
        self.0.page_rows()
    }
    fn scroll(&mut self, delta: i32) {
        self.0.scroll(delta);
    }
    fn publish(&mut self, next: &Self, scroll: i32) {
        self.0.publish(&next.0, scroll);
    }
}

pub fn text_due(state: &Text, input: &Input) -> bool {
    let mut tab = state.tabs[usize::from(state.tab.min(3))].0;
    tab.last_repeat = state.last_repeat;
    tab.interest(input.now_ms).due(input)
}

// Keep the semantic projection off the popup, admission and activation paths.
#[inline(never)]
pub fn text_input(state: &mut Text, input: &Input) -> text::Action {
    let key = |mask: u32| Key {
        pressed: input.pressed & mask != 0,
        released: input.released & mask != 0,
        held: input.held & mask != 0,
    };
    state.update(text::Input {
        back: input.released & model::BACK != 0,
        confirm: input.released & model::CONFIRM != 0,
        tap: if input.touch_flags & model::TOUCH_RELEASED != 0 {
            match input.action {
                2 => u8::try_from(input.value).ok().map(Tap::Tab),
                1 => Some(Tap::Row(input.value)),
                _ => None,
            }
        } else {
            None
        },
        page: match input.swipe {
            model::SWIPE_UP => 1,
            model::SWIPE_DOWN => -1,
            _ => 0,
        },
        next: key(model::NAV_NEXT),
        previous: key(model::NAV_PREVIOUS),
        now_ms: input.now_ms,
        held_ms: input.held_ms,
    })
}

pub mod buttons;
pub mod navigation;
pub mod root;

pub mod labels;
pub mod menu;
pub mod text_view;
pub mod text_visit;
