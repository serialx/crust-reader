#![forbid(unsafe_code)]
use super::state::*;
use crate::{
    model::Metrics,
    scene::{Arena, Command, Error, Kind, Rect, Refresh, TruncatingArena},
};
pub const TITLE: u32 = 1;
pub const BODY: u32 = 2;
pub const CANCEL: u32 = 3;
pub const CONFIRM: u32 = 4;
pub const READOUT: u32 = 5;
pub const MINIMUM: u32 = 6;
pub const MAXIMUM: u32 = 7;
pub const HINT1: u32 = 8;
pub const HINT2: u32 = 9;
pub const BRIGHT_LABEL: u32 = 10;
pub const WARM_LABEL: u32 = 11;
pub const BRIGHT_VALUE: u32 = 12;
pub const WARM_VALUE: u32 = 13;
pub const ON: u32 = 14;
pub const OFF: u32 = 15;
pub const AUTHOR: u32 = 16;
pub const SOURCE: u32 = 17;
pub const METADATA: u32 = 18;
pub const STATUS: u32 = 19;
pub const COPIES: u32 = 20;
pub const HOLDS: u32 = 21;
pub const DESCRIPTION_HEADING: u32 = 22;
pub const DESCRIPTION: u32 = 23;
pub const ACTION_LABEL: u32 = 24;
pub const MORE_LABEL: u32 = 25;
pub const MINUS: u32 = 26;
pub const PLUS: u32 = 27;
pub const KEYPAD: u32 = 113;
pub const KEYPAD_HINT: u32 = 28;
pub const KEY_ZERO: u32 = 30;
pub const KEY_OK: u32 = 40;
pub const KEY_DELETE: u32 = 41;
pub const KEY_FOOTER: u32 = 42;
pub const HEADER: u32 = 1000;
pub const FOOTER: u32 = 1001;
pub const COVER: u32 = 1002;
pub const HTML: u32 = 1003;
pub const QR: u32 = 1004;
pub const BATTERY: u32 = 1005;
pub const SUN: u32 = 1010;
pub const SUN_FILLED: u32 = 1011;
pub const MOON: u32 = 1012;
pub const REFRESH_ICON: u32 = 1013;
pub const ORIENTATION_ICON: u32 = 1014;
pub const TOUCH_ICON: u32 = 1015;
pub const BLUETOOTH: u32 = 1016;
pub const BLUETOOTH_OFF: u32 = 1017;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Layout {
    pub screen: Rect,
    pub safe: Rect,
    pub body_font: i32,
    pub small_font: i32,
    pub title_font: i32,
    pub readout_font: i32,
    pub top_padding: i16,
    pub header_height: i16,
    pub spacing: i16,
    pub hints_height: i16,
    pub home_top_padding: i16,
    pub battery_height: i16,
    pub popup_padding: i16,
    pub popup_gap: i16,
    pub popup_side_margin: i16,
    pub selection_padding: i16,
    pub space_sm: i16,
    pub space_md: i16,
    pub space_lg: i16,
    pub row_height: i16,
    pub min_touch: i16,
    pub popup_radius: u8,
    pub popup_border: u8,
    pub row_radius: u8,
    pub selection: u8,
    pub control_radius: u8,
    pub capsule_radius: u8,
    pub sheet_radius: u8,
    pub body_bold: u8,
    pub touch: u8,
    pub light_present: u8,
    pub has_warmth: u8,
    pub show_cover: u8,
    pub html_description: u8,
    pub switch_owns_night: u8,
    pub switch_owns_touch: u8,
    pub screen_orientation: u8,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Facts {
    pub metrics: Layout,
    pub width: i16,
    pub height: i16,
    pub top: i16,
    pub right: i16,
    pub bottom: i16,
    pub left: i16,
    pub edge_buttons: u8,
}

impl Facts {
    pub(crate) fn screen(&self) -> Rect {
        rect(0, 0, self.width, self.height)
    }

    pub(crate) fn safe_rect(&self) -> Rect {
        Rect {
            x: self.left,
            y: self.top,
            w: self.width.wrapping_sub(self.left).wrapping_sub(self.right),
            h: self.height.wrapping_sub(self.top).wrapping_sub(self.bottom),
        }
    }

    pub fn compose(&self, body_line_height: i32) -> Layout {
        // Match DeviceContext::safeRect and themeTokensForLineHeight, including
        // the SDK defaults for a missing font. Hints are reserved by the view.
        let line = i32::from(body_line_height as i16);
        Layout {
            screen: self.screen(),
            safe: self.safe_rect(),
            space_sm: (line / 6).max(4) as i16,
            space_md: 8,
            space_lg: 16,
            row_height: if line > 0 { (line * 2 + 8) as i16 } else { 44 },
            min_touch: (line + 14).max(44) as i16,
            ..self.metrics
        }
    }
}

/// UITheme::getScreenSafeArea with front hints. The bezel is already oriented.
pub fn option_area(mut area: Rect, hints: i16, orientation: u8) -> Rect {
    match orientation {
        0 => area.h -= hints,
        1 => {
            area.x += hints;
            area.w -= hints;
        }
        2 => {
            area.y += hints;
            area.h -= hints;
        }
        3 => area.w -= hints,
        _ => {}
    }
    area
}

pub(crate) fn dialog_width(bounds: Rect, margin: i16) -> i16 {
    (bounds.w * 3 / 4).min(bounds.w - 2 * margin)
}

pub(crate) fn centered(bounds: Rect, width: i16, height: i16) -> Rect {
    rect(
        bounds.x + (bounds.w - width) / 2,
        bounds.y + (bounds.h - height) / 2,
        width,
        height,
    )
}

/// Fixed choices follow the selected row if the safe area is short.
pub(crate) fn option_rows(
    available: i16,
    step: i16,
    count: i16,
    selected: i16,
) -> core::ops::Range<i16> {
    let visible = (available / step.max(1)).clamp(1, count);
    let first = (selected + 1 - visible).clamp(0, count - visible);
    first..first + visible
}

pub trait Texts {
    fn present(&self, handle: u32) -> Result<bool, Error>;
    fn height(
        &self,
        handle: u32,
        font: i32,
        width: i16,
        style: u8,
        lines: u8,
    ) -> Result<i16, Error>;
}
fn rect(x: i16, y: i16, w: i16, h: i16) -> Rect {
    Rect { x, y, w, h }
}
#[inline(never)]
fn inset(r: Rect, x: i16, y: i16) -> Rect {
    rect(r.x + x, r.y + y, (r.w - 2 * x).max(0), (r.h - 2 * y).max(0))
}
fn take(r: &mut Rect, h: i16, gap: i16) -> Rect {
    let h = h.min(r.h);
    if h <= 0 || r.w <= 0 {
        return Rect::default();
    }
    let out = rect(r.x, r.y, r.w, h);
    let used = (h + gap).min(r.h);
    r.y += used;
    r.h -= used;
    out
}
mod widgets;
use widgets::Widgets;
type View<'a, 'b> = Widgets<'a, Arena<'b>>;

impl View<'_, '_> {
    fn media_text(
        &mut self,
        area: &mut Rect,
        handle: u32,
        bold: u8,
        lines: u8,
        gap: i16,
    ) -> Result<(), Error> {
        let font = self.layout.body_font;
        let line = self.line(font)?;
        if !self.texts.present(handle)? || area.w <= 0 || area.h < line {
            return Ok(());
        }
        let lines = lines.min((area.h / line).min(255) as u8);
        let h = self
            .texts
            .height(handle, font, area.w, bold, lines)?
            .min(area.h);
        self.text(
            handle,
            rect(area.x, area.y, area.w, h),
            font,
            bold,
            0,
            lines,
            0,
        )?;
        let used = (h + gap).min(area.h);
        area.y += used;
        area.h -= used;
        Ok(())
    }
    fn details(&mut self, feedback: &mut Feedback) -> Result<(), Error> {
        let l = *self.layout;
        let top = l.top_padding + l.header_height + l.spacing;
        let bottom = (l.screen.h - l.hints_height).min(l.safe.y + l.safe.h);
        let top = top.max(l.safe.y);
        let outer = rect(l.safe.x, top, l.safe.w, (bottom - top).max(0));
        self.fill(outer, 1, 0, 0)?;
        let mut body = inset(outer, 16, 16);
        if body.w <= 0 || body.h <= 0 {
            return Ok(());
        }
        let line = self.line(l.body_font)?;
        let action_h = l.row_height.max(l.min_touch).max(line + 4).max(44);
        for (label, action) in [(ACTION_LABEL, PRIMARY), (MORE_LABEL, MORE)] {
            let present = self.texts.present(label)?
                && (action != MORE || self.texts.present(DESCRIPTION)?);
            if present && body.h >= action_h {
                let r = rect(body.x, body.y + body.h - action_h, body.w, action_h);
                body.h -= (action_h + 8).min(body.h);
                self.button(
                    r,
                    label,
                    action,
                    0,
                    l.body_font,
                    l.body_bold,
                    l.control_radius,
                    1,
                    false,
                    false,
                )?;
            }
        }
        if body.h <= 0 {
            return Ok(());
        }
        let mut availability_h = 0;
        for h in [STATUS, COPIES, HOLDS] {
            if self.texts.present(h)? {
                availability_h += line + 6
            }
        }
        if availability_h > 0 {
            availability_h += 10
        }
        let has_source = self.texts.present(SOURCE)?;
        let hero_h = if l.show_cover != 0 {
            192
        } else {
            (if has_source { 4 } else { 3 }) * line + 20 + if has_source { 6 } else { 0 }
        };
        let budget = body.h - availability_h - 12;
        let hero_h = hero_h.min(budget.max(body.h / 2));
        let mut hero = take(&mut body, hero_h, 12);
        self.fill(hero, 1, 0, 0)?;
        if l.show_cover != 0 {
            let w = 128.min(hero.w / 3).min(hero.h * 128 / 192);
            if w > 0 {
                feedback.cover = rect(hero.x, hero.y, w, w * 192 / 128);
                self.resource(COVER, feedback.cover)?;
                let used = (w + 16).min(hero.w);
                hero.x += used;
                hero.w -= used;
            }
        }
        self.media_text(
            &mut hero,
            TITLE,
            1,
            if l.show_cover != 0 { 3 } else { 2 },
            10,
        )?;
        self.media_text(
            &mut hero,
            AUTHOR,
            l.body_bold,
            if l.show_cover != 0 { 2 } else { 1 },
            10,
        )?;
        self.media_text(&mut hero, SOURCE, l.body_bold, 1, 6)?;
        if availability_h > 0 {
            let mut area = take(&mut body, availability_h, 12);
            self.fill(area, 1, 0, 0)?;
            self.fill(rect(area.x, area.y, area.w, 1.min(area.h)), 0, 0, 0)?;
            area.y += 10;
            area.h = (area.h - 10).max(0);
            self.media_text(&mut area, STATUS, 1, 1, 6)?;
            self.media_text(&mut area, COPIES, l.body_bold, 1, 6)?;
            self.media_text(&mut area, HOLDS, l.body_bold, 1, 6)?;
        }
        self.media_text(&mut body, METADATA, l.body_bold, 3, 12)?;
        self.media_text(&mut body, DESCRIPTION_HEADING, 1, 1, 8)?;
        if l.html_description != 0 && body.w > 0 && body.h > 0 {
            feedback.description = body;
            self.resource(HTML, body)?;
        } else {
            self.media_text(&mut body, DESCRIPTION, l.body_bold, 255, 0)?;
        }
        Ok(())
    }
    fn slider_row(&mut self, y: i16, warm: bool) -> Result<(), Error> {
        let l = *self.layout;
        let line = self.line(l.small_font)?;
        let x = l.safe.x + 16;
        let width = l.safe.w - 32;
        let caption = rect(x, y, width, line);
        self.text(
            if warm { WARM_LABEL } else { BRIGHT_LABEL },
            caption,
            l.small_font,
            1,
            0,
            1,
            0,
        )?;
        self.text(
            if warm { WARM_VALUE } else { BRIGHT_VALUE },
            caption,
            l.small_font,
            1,
            2,
            1,
            0,
        )?;
        let y = y + line + l.space_md;
        let mut right = x + width;
        let step = if warm { WARMTH_STEP } else { BRIGHTNESS_STEP };
        if !warm && self.state.switch_owns_light == 0 {
            let r = rect(right - 56, y, 56, 56);
            self.hit(r, TOGGLE, 0, 1)?;
            let active = self.state.active_action == TOGGLE;
            self.fill(r, u8::from(!active), l.control_radius, 0)?;
            self.stroke(r, 2, l.control_radius)?;
            self.arena.push(Command {
                kind: Kind::Bitmap as u8,
                rect: rect(r.x + 12, r.y + 12, 32, 32),
                resource: if self.state.light_on != 0 {
                    SUN_FILLED
                } else {
                    SUN
                },
                generation: 1,
                paint: u8::from(active),
                ..Command::default()
            })?;
            right -= 56 + l.space_md;
        }
        self.button(
            rect(x, y, 56, 56),
            MINUS,
            step,
            -1,
            l.title_font,
            1,
            l.control_radius,
            2,
            false,
            false,
        )?;
        let plus = right - 56;
        self.button(
            rect(plus, y, 56, 56),
            PLUS,
            step,
            1,
            l.title_font,
            1,
            l.control_radius,
            2,
            false,
            false,
        )?;
        self.capsule(
            rect(
                x + 56 + l.space_md,
                y,
                plus - l.space_md - x - 56 - l.space_md,
                56,
            ),
            i32::from(if warm {
                self.state.warmth
            } else {
                self.state.brightness
            }),
            100,
            if warm { WARMTH } else { BRIGHTNESS },
        )
    }
    fn frontlight(&mut self, feedback: &mut Feedback) -> Result<(), Error> {
        const TILE_SIZE: i16 = 56;
        let l = *self.layout;
        let line = self.line(l.small_font)?;
        let battery = l.battery_height.max(line);
        let row_h = line + l.space_md + 56 + 2 * l.space_md;
        let mut bottom = l.space_md + battery + l.space_md;
        if l.light_present != 0 {
            bottom += row_h;
            if l.has_warmth != 0 {
                bottom += row_h
            }
            bottom += l.space_sm
        }
        if l.touch != 0 {
            bottom += TILE_SIZE
        }
        bottom += 2 * (l.space_lg + l.space_md) + 5;
        feedback.panel_bottom = bottom;
        let sheet_h = bottom + l.safe.y.max(0);
        self.fill(rect(0, 0, l.screen.w, sheet_h), 1, l.sheet_radius, 12)?;
        self.fill(rect(0, sheet_h - 2, l.screen.w, 2), 0, 0, 0)?;
        self.fill(
            rect(
                (l.screen.w - 72) / 2,
                sheet_h - l.space_lg - l.space_md - 5,
                72,
                5,
            ),
            0,
            2,
            0,
        )?;
        self.resource(
            BATTERY,
            rect(
                0,
                l.top_padding,
                l.screen.w,
                l.home_top_padding - l.top_padding,
            ),
        )?;
        let mut y = l.safe.y + l.space_md + battery + l.space_md;
        if l.light_present != 0 {
            self.slider_row(y, false)?;
            y += row_h;
            if l.has_warmth != 0 {
                self.slider_row(y, true)?;
                y += row_h;
            }
            y += l.space_sm;
        }
        if l.touch != 0 {
            let row = rect(l.safe.x + 16, y, l.safe.w - 32, TILE_SIZE);
            let ble_icon = if self.state.ble_enabled != 0 {
                BLUETOOTH
            } else {
                BLUETOOTH_OFF
            };
            let tile_count = 4 + usize::from(self.state.ble_compiled != 0);
            for (i, handle) in [MOON, REFRESH_ICON, ORIENTATION_ICON, TOUCH_ICON, ble_icon]
                .into_iter()
                .take(tile_count)
                .enumerate()
            {
                let left = row.x + (i32::from(row.w) * i as i32 / tile_count as i32) as i16;
                let right = row.x + (i32::from(row.w) * (i as i32 + 1) / tile_count as i32) as i16;
                let slot = rect(left, y, right - left, row.h);
                let control = rect(left + (slot.w - TILE_SIZE) / 2, y, TILE_SIZE, TILE_SIZE);
                let enabled = match i {
                    0 => self.state.inverted != 0,
                    3 => self.state.touch_mode != 0,
                    4 => self.state.ble_enabled != 0,
                    _ => false,
                };
                if enabled {
                    self.fill(control, 0, l.control_radius, 0)?
                } else {
                    self.stroke(control, 2, l.control_radius)?
                }
                let rotation = l.screen_orientation.wrapping_sub(self.state.orientation) % 4;
                let icon = rect(control.x + 12, control.y + 12, 32, 32);
                self.arena.push(Command {
                    kind: Kind::Bitmap as u8,
                    rect: icon,
                    resource: handle,
                    generation: 1,
                    paint: u8::from(enabled),
                    style: if i == 2 { rotation } else { 0 },
                    ..Command::default()
                })?;
                if i == 2 {
                    let r = match rotation {
                        0 => rect(4, 29, 24, 3),
                        1 => rect(0, 4, 3, 24),
                        2 => rect(4, 0, 24, 3),
                        _ => rect(29, 4, 3, 24),
                    };
                    self.fill(rect(icon.x + r.x, icon.y + r.y, r.w, r.h), 0, 0, 0)?;
                }
                let switch_owned =
                    (i == 0 && l.switch_owns_night != 0) || (i == 3 && l.switch_owns_touch != 0);
                if !switch_owned {
                    self.hit(slot, TILE, i as i32, 1)?;
                }
            }
        }
        Ok(())
    }
}
pub fn view(
    arena: &mut Arena<'_>,
    state: &State,
    layout: &Layout,
    metrics: &mut dyn Metrics,
    texts: &dyn Texts,
    _previous: Feedback,
) -> Result<(Feedback, Refresh), Error> {
    let screen = validate(state, layout)?;
    if screen == Screen::Frontlight {
        return Err(Error::Invalid);
    }
    let mut v = View {
        arena,
        layout,
        state,
        metrics,
        texts,
    };
    let mut feedback = Feedback {
        clean_revision: state.clean_revision,
        ..Feedback::default()
    };
    if matches!(screen, Screen::Confirmation | Screen::Details | Screen::Qr) {
        v.arena.push(Command {
            kind: Kind::Clear as u8,
            rect: layout.screen,
            paint: 1,
            ..Command::default()
        })?;
    }
    if screen == Screen::Confirmation {
        v.resource(FOOTER, layout.screen)?;
    }
    match screen {
        Screen::Confirmation => v.popup(false, false, None)?,
        Screen::Interval => v.popup(true, false, None)?,
        Screen::Details => {
            v.resource(
                HEADER,
                rect(0, layout.top_padding, layout.screen.w, layout.header_height),
            )?;
            v.details(&mut feedback)?;
        }
        Screen::Frontlight => return Err(Error::Invalid),
        Screen::Qr => {
            v.resource(
                HEADER,
                rect(0, layout.top_padding, layout.screen.w, layout.header_height),
            )?;
            v.resource(
                QR,
                rect(
                    20,
                    layout.top_padding + layout.header_height + layout.spacing,
                    layout.screen.w - 40,
                    layout.screen.h
                        - layout.top_padding
                        - layout.header_height
                        - 2 * layout.spacing
                        - 40,
                ),
            )?;
        }
    }
    if matches!(screen, Screen::Interval | Screen::Details | Screen::Qr) {
        v.resource(FOOTER, layout.screen)?;
    }
    Ok((feedback, Refresh::Fast))
}

/// Percent's drawing budget is independent of the strict utility scenes.
pub fn interval_view(
    arena: &mut TruncatingArena<'_>,
    state: &State,
    layout: &Layout,
    metrics: &mut dyn Metrics,
    texts: &dyn Texts,
    pad: Option<crate::reader::percent::Keypad>,
) -> Result<(Feedback, Refresh), Error> {
    if validate(state, layout)? != Screen::Interval {
        return Err(Error::Invalid);
    }
    let mut widgets = Widgets {
        arena,
        layout,
        state,
        metrics,
        texts,
    };
    widgets.popup(true, true, pad)?;
    widgets.resource(
        if pad.is_some() { KEY_FOOTER } else { FOOTER },
        layout.screen,
    )?;
    Ok((
        Feedback {
            clean_revision: state.clean_revision,
            ..Feedback::default()
        },
        Refresh::Fast,
    ))
}

pub fn frontlight_view(
    arena: &mut Arena<'_>,
    state: &State,
    layout: &Layout,
    metrics: &mut dyn Metrics,
    texts: &dyn Texts,
    previous: Feedback,
) -> Result<(Feedback, Refresh), Error> {
    if validate(state, layout)? != Screen::Frontlight {
        return Err(Error::Invalid);
    }
    let mut v = View {
        arena,
        layout,
        state,
        metrics,
        texts,
    };
    let mut feedback = Feedback {
        clean_revision: state.clean_revision,
        ..Feedback::default()
    };
    v.frontlight(&mut feedback)?;
    Ok((
        feedback,
        if previous.clean_revision != state.clean_revision {
            Refresh::Half
        } else {
            Refresh::Fast
        },
    ))
}

#[inline(never)]
fn validate(state: &State, layout: &Layout) -> Result<Screen, Error> {
    let screen = Screen::from_byte(state.kind).ok_or(Error::Invalid)?;
    if [
        layout.top_padding,
        layout.header_height,
        layout.spacing,
        layout.hints_height,
        layout.home_top_padding,
        layout.battery_height,
        layout.popup_padding,
        layout.popup_gap,
        layout.popup_side_margin,
        layout.selection_padding,
        layout.space_sm,
        layout.space_md,
        layout.space_lg,
        layout.row_height,
        layout.min_touch,
    ]
    .iter()
    .any(|v| !(0..=512).contains(v))
        || layout.safe.x < 0
        || layout.safe.y < 0
        || i32::from(layout.safe.x) + i32::from(layout.safe.w) > i32::from(layout.screen.w)
        || i32::from(layout.safe.y) + i32::from(layout.safe.h) > i32::from(layout.screen.h)
        || i64::from(state.maximum) - i64::from(state.minimum) > i64::from(i32::MAX)
    {
        return Err(Error::Invalid);
    }
    if layout.screen.x != 0
        || layout.screen.y != 0
        || !(1..=4096).contains(&layout.screen.w)
        || !(1..=4096).contains(&layout.screen.h)
        || layout.safe.w < 0
        || layout.safe.h < 0
        || layout.popup_padding < 0
        || layout.popup_side_margin < 0
        || layout.popup_gap < 0
        || state.minimum > state.maximum
    {
        return Err(Error::Invalid);
    }
    Ok(screen)
}
