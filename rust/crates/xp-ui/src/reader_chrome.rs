#![allow(unsafe_code)]
//! Reader screen policy and placement. Resource callbacks borrow existing book
//! windows and font services; no screen data is allocated by this module.
use crate::{
    model::{self, Effect, EffectKind, Input, Interest},
    scene::{Arena, Command, Error, Kind, Rect},
};

pub mod hits;
pub mod list;
pub mod menu;
pub mod runtime;
#[cfg(test)]
mod tests;
pub mod toolbar;

pub const ACTIONS: u8 = 4;
pub const DELETE: u8 = 5;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ListModel {
    pub list: model::ListState,
    pub revealed: i32,
    pub long_press_consumed: u8,
    pub reserved: [u8; 3],
}

impl ListModel {
    pub fn new(selected: i32) -> Self {
        Self {
            list: model::ListState::new(selected),
            revealed: -1,
            long_press_consumed: 0,
            reserved: [0; 3],
        }
    }
    pub fn interest(&self, kind: list::Screen, now: u32) -> Interest {
        let mut interest = self.list.interest(now);
        if matches!(kind, list::Screen::Bookmarks | list::Screen::Clippings) {
            interest.pressed |= model::CONFIRM;
            interest.held |= model::CONFIRM;
            interest.held_after_ms = 500;
            interest.deadline_enabled = 0;
            interest.touch_flags |= model::TOUCH_HELD;
        }
        if kind == list::Screen::Bookmarks {
            interest.swipes |= (1 << model::SWIPE_LEFT) | (1 << model::SWIPE_RIGHT);
        }
        interest
    }
    pub fn update(
        &mut self,
        input: Input,
        count: u16,
        present: bool,
        kind: list::Screen,
        long_press: bool,
        swipe_row: i32,
    ) -> Effect {
        let actions = matches!(kind, list::Screen::Bookmarks | list::Screen::Clippings);
        if actions && long_press {
            if self.revealed >= 0 && input.action == 1 {
                self.revealed = -1;
                return Effect {
                    invalidate: 1,
                    ..Effect::default()
                };
            }
            if input.action == 1 && input.value >= 0 && input.value < i32::from(count) {
                self.list.selected = input.value;
            }
            self.long_press_consumed = 1;
            if self.list.selected >= 0 && self.list.selected < i32::from(count) {
                return Effect {
                    kind: ACTIONS,
                    value: self.list.selected,
                    ..Effect::default()
                };
            }
            return Effect::default();
        }
        if self.revealed >= 0 {
            let button_close = input.released & (model::BACK | model::CONFIRM) != 0;
            // A swipe also releases the contact, but has no tap coordinates.
            let tap = input.touch_flags & model::TOUCH_RELEASED != 0
                && input.touch_x >= 0
                && input.touch_y >= 0;
            let close = button_close || tap || input.swipe == model::SWIPE_RIGHT;
            if close {
                let row = self.revealed;
                self.revealed = -1;
                return Effect {
                    kind: if !button_close && tap && input.action == 2 && input.value == row {
                        DELETE
                    } else {
                        0
                    },
                    value: row,
                    invalidate: 1,
                    ..Effect::default()
                };
            }
        }
        if kind == list::Screen::Bookmarks
            && input.swipe == model::SWIPE_LEFT
            && swipe_row >= 0
            && swipe_row < i32::from(count)
        {
            self.revealed = swipe_row;
            return Effect {
                invalidate: 1,
                ..Effect::default()
            };
        }
        if input.swipe == model::SWIPE_UP
            || input.swipe == model::SWIPE_DOWN
            || input.pressed & (model::NAV_NEXT | model::NAV_PREVIOUS) != 0
        {
            self.revealed = -1;
        }
        if input.pressed & model::CONFIRM != 0 {
            self.long_press_consumed = 0;
        }
        if input.released & model::CONFIRM != 0 && self.long_press_consumed != 0 {
            self.long_press_consumed = 0;
            return Effect::default();
        }
        self.list.update(input, i32::from(count), present)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FootnoteState {
    pub selected: i32,
    pub last_move_ms: u32,
}

impl FootnoteState {
    pub fn interest(&self, now: u32) -> Interest {
        Interest {
            pressed: model::SCREEN_LEFT
                | model::SCREEN_RIGHT
                | model::SCREEN_UP
                | model::SCREEN_DOWN,
            released: model::BACK | model::CONFIRM | model::POWER,
            held: model::SCREEN_LEFT | model::SCREEN_RIGHT,
            held_after_ms: 500,
            deadline_ms: self.last_move_ms.wrapping_add(500),
            deadline_enabled: u8::from(now.wrapping_sub(self.last_move_ms) < 500),
            ..Interest::default()
        }
    }

    pub fn update(&mut self, input: Input, count: u16) -> Effect {
        if input.released & model::BACK != 0 {
            return Effect {
                kind: EffectKind::Cancel as u8,
                ..Effect::default()
            };
        }
        if count == 0 {
            return Effect::default();
        }
        if input.released & (model::CONFIRM | model::POWER) != 0 {
            return Effect {
                kind: EffectKind::Activate as u8,
                value: self.selected,
                ..Effect::default()
            };
        }
        let repeat = input.held_ms >= 500 && input.now_ms.wrapping_sub(self.last_move_ms) >= 500;
        let left = input.pressed & model::SCREEN_LEFT != 0
            || repeat && input.held & model::SCREEN_LEFT != 0;
        let right = input.pressed & model::SCREEN_RIGHT != 0
            || repeat && input.held & model::SCREEN_RIGHT != 0;
        let moved = if (left || input.pressed & model::SCREEN_UP != 0) && self.selected > 0 {
            self.selected -= 1;
            if left {
                self.last_move_ms = input.now_ms;
            }
            true
        } else if (right || input.pressed & model::SCREEN_DOWN != 0)
            && self.selected < i32::from(count) - 1
        {
            self.selected += 1;
            if right {
                self.last_move_ms = input.now_ms;
            }
            true
        } else {
            false
        };
        Effect {
            invalidate: u8::from(moved),
            ..Effect::default()
        }
    }
}

pub fn footnote_view(
    arena: &mut Arena<'_>,
    screen: Rect,
    link: Rect,
    margin_left: i16,
    margin_top: i16,
) -> Result<Rect, Error> {
    if screen.x != 0
        || screen.y != 0
        || !(1..=8192).contains(&screen.w)
        || !(1..=8192).contains(&screen.h)
    {
        return Err(Error::Invalid);
    }
    let x = i32::from(link.x) + i32::from(margin_left);
    let y = i32::from(link.y) + i32::from(margin_top);
    let hx = (x - 2).max(0);
    let hy = (y - 2).max(0);
    let rect = Rect {
        x: i16::try_from(hx).map_err(|_| Error::Invalid)?,
        y: i16::try_from(hy).map_err(|_| Error::Invalid)?,
        w: i16::try_from(i32::from(link.w) + 4 + (x - 2).min(0)).map_err(|_| Error::Invalid)?,
        h: i16::try_from(i32::from(link.h) + 4 + (y - 2).min(0)).map_err(|_| Error::Invalid)?,
    };
    if link.w > 0 && link.h > 0 && rect.w > 0 && rect.h > 0 {
        arena.push(Command {
            kind: Kind::InkShade as u8,
            rect: Rect {
                x: i16::try_from(x).map_err(|_| Error::Invalid)?,
                y: i16::try_from(y).map_err(|_| Error::Invalid)?,
                ..link
            },
            ..Command::default()
        })?;
        arena.push(Command {
            kind: Kind::Stroke as u8,
            width: 1,
            rect: Rect {
                x: i16::try_from(x - 2).map_err(|_| Error::Invalid)?,
                y: i16::try_from(y - 2).map_err(|_| Error::Invalid)?,
                w: link.w.checked_add(4).ok_or(Error::Invalid)?,
                h: link.h.checked_add(4).ok_or(Error::Invalid)?,
            },
            ..Command::default()
        })?;
    }
    Ok(rect)
}

/// The render task publishes the layout and contact guards under the same lock.
#[repr(C)]
pub struct EndInput {
    pub list: *mut model::ListState,
    pub hits: *const hits::Layout,
    pub suppressed: u32,
    pub last_held: u32,
    pub count: u16,
    pub suppressed_contact: u8,
    pub last_contact: u8,
    pub failed: u8,
    pub resident: u8,
    pub use_press: u8,
}

#[repr(C)]
pub struct EndResult {
    pub open_row: i32,
    pub action: u8,
    pub feedback: u8,
}

impl EndInput {
    /// # Safety
    /// The widget lock protects the exclusive list and optional disjoint hit layout.
    pub unsafe fn update(&mut self, mut frame: Input) -> EndResult {
        use crate::reader::values;
        // The shared snapshot also includes raw directional and page buttons.
        const BUTTONS: u32 = model::BACK | model::CONFIRM | model::NAV_NEXT | model::NAV_PREVIOUS;
        let contact = frame.touch_flags & (model::TOUCH_PRESSED | model::TOUCH_HELD) != 0;
        let held_over = self.suppressed & (frame.held | frame.released | frame.pressed) != 0
            || (self.suppressed_contact != 0 && frame.touch_flags != 0);
        self.last_held = frame.held & BUTTONS;
        self.last_contact = u8::from(contact);
        if self.failed != 0 {
            self.suppressed |= self.last_held;
            self.suppressed_contact |= self.last_contact;
        }
        self.suppressed &= self.last_held;
        self.suppressed_contact &= self.last_contact;
        if self.failed != 0 || held_over {
            // Keep long Back available to the parent even after a failed paint.
            let action = if frame.released & model::BACK != 0 {
                if frame.held_ms < 1000 {
                    values::END_LAST_PAGE
                } else {
                    0
                }
            } else if self.resident != 0
                && (held_over
                    || (frame.pressed & BUTTONS == 0
                        && frame.touch_flags & model::TOUCH_PRESSED == 0))
            {
                0
            } else {
                values::END_REDRAW
            };
            return EndResult {
                open_row: -1,
                action: action as u8,
                feedback: 0,
            };
        }

        if frame.touch_flags != 0 {
            if let Some(hit) = unsafe { self.hits.as_ref() }
                .and_then(|layout| layout.hit(frame.touch_x, frame.touch_y))
            {
                frame.action = hit.action;
                frame.value = hit.value;
            }
        }
        let effect = end_update(
            unsafe { &mut *self.list },
            frame,
            self.count,
            self.use_press != 0,
        );
        let action = u32::from(effect.kind);
        EndResult {
            open_row: if action == values::END_OPEN_BOOK {
                effect.value
            } else {
                -1
            },
            action: effect.kind,
            feedback: u8::from(
                frame.action != 0
                    && frame.touch_flags & model::TOUCH_RELEASED != 0
                    && matches!(action, values::END_OPEN_BOOK | values::END_GO_HOME),
            ),
        }
    }
}

pub fn end_update(
    state: &mut model::ListState,
    input: Input,
    count: u16,
    use_press: bool,
) -> Effect {
    if count == 0 {
        return Effect::default();
    }
    state.selected = state.selected.clamp(0, i32::from(count) - 1);
    let tap = input.touch_flags & model::TOUCH_RELEASED != 0
        && input.action == 1
        && input.value >= 0
        && input.value < i32::from(count);
    if tap {
        state.selected = input.value;
    }
    if tap || input.released & model::CONFIRM != 0 {
        return Effect {
            value: state.selected,
            kind: if state.selected < i32::from(count) - 1 {
                2
            } else {
                3
            },
            ..Effect::default()
        };
    }
    if input.released & model::BACK != 0 && input.held_ms < 1000 {
        return Effect {
            kind: 4,
            ..Effect::default()
        };
    }
    let edges = if use_press {
        input.pressed
    } else {
        input.released
    };
    let step = if edges & model::NAV_PREVIOUS != 0 {
        -1
    } else if edges & model::NAV_NEXT != 0 {
        1
    } else {
        0
    };
    if step != 0 {
        state.select((state.selected + step).rem_euclid(i32::from(count)));
        return Effect {
            kind: 1,
            invalidate: 1,
            ..Effect::default()
        };
    }
    Effect::default()
}
