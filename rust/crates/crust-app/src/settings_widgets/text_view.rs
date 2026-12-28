#![forbid(unsafe_code)]
use super::{Tab, Text as State};
use crate::settings::text::Values;
use core::mem::MaybeUninit;
use xp_ui::{
    list,
    reader_chrome::{
        hits::Layout as Hits,
        list::{Content, Resources, Row, Screen, FOOTER, HEADER},
    },
    scene::{Arena, Command, Error, Interaction, Kind, Rect, Refresh, MAX_COMMAND_BYTES},
};
pub const PREVIEW: u32 = 0x8000_0020;
pub const TAB_BASE: u32 = 0x8000_0030;
pub use xp_ui::text_settings::view::Layout;
fn resource(arena: &mut Arena<'_>, rect: Rect, id: u32, g: u32) -> Result<(), Error> {
    arena.push(Command {
        kind: Kind::Page as u8,
        rect,
        resource: id,
        generation: g,
        ..Command::default()
    })
}
fn i16n(v: i32) -> Result<i16, Error> {
    i16::try_from(v).map_err(|_| Error::Invalid)
}
fn tabs(
    arena: &mut Arena<'_>,
    tab: u8,
    focused: bool,
    l: Layout,
    area: Rect,
    r: &mut dyn Resources,
    g: u32,
) -> Result<i16, Error> {
    let full = l.full_slot != 0;
    let t = l.theme;
    let font = if full { t.body_font } else { t.small_font };
    let band = i16n(
        (if t.touch != 0 {
            50
        } else {
            i32::from(t.tab_height)
        })
        .max(r.line(font)? + 10),
    )?;
    let divider = l.underline.max(1);
    let rect = Rect {
        x: area.x - l.bezel.x,
        y: area.y,
        w: area.w + t.screen.w - l.bezel.w,
        h: band,
    };
    if focused && !full {
        arena.push(Command {
            rect,
            paint: 2,
            ..Command::default()
        })?;
    }
    let slots = Rect {
        x: area.x + l.side_padding,
        y: area.y,
        w: area.w - 2 * l.side_padding,
        h: band - divider,
    };
    let gap = if full { 0 } else { l.tab_spacing.max(0) };
    let slot_width = (slots.w - 3 * gap) / 4;
    if slot_width <= 8 || slots.h < 12 {
        return Err(Error::Invalid);
    }
    for i in 0..4 {
        let x = slots.x + i * (slot_width + gap);
        let slot = Rect {
            x,
            y: slots.y,
            w: if i == 3 {
                slots.x + slots.w - x
            } else {
                slot_width
            },
            h: slots.h,
        };
        let top = if full { 4 } else { 2 };
        let bottom = if full {
            7
        } else if focused {
            4
        } else {
            0
        };
        let mut pill = Rect {
            x: slot.x + 4,
            y: slot.y + top,
            w: slot.w - 8,
            h: slot.h - top - bottom,
        };
        if pill.w <= 0 || pill.h <= 0 {
            pill = slot;
        }
        let selected = i as u8 == tab;
        if selected {
            arena.push(Command {
                rect: pill,
                paint: if focused {
                    0
                } else if full {
                    3
                } else {
                    2
                },
                radius: if focused || full { t.row_radius } else { 0 },
                ..Command::default()
            })?;
            if !focused && !full {
                arena.push(Command {
                    rect: Rect {
                        y: pill.y + pill.h - 2,
                        h: 2,
                        ..pill
                    },
                    ..Command::default()
                })?;
            }
        }
        let mut content = Rect {
            y: pill.y + 2,
            h: pill.h - 4,
            ..pill
        };
        if content.h <= 0 {
            content = pill;
        }
        arena.push(Command {
            kind: Kind::TextHandle as u8,
            rect: content,
            resource: TAB_BASE + i as u32,
            generation: g,
            font,
            style: if full { t.title_bold } else { 0 },
            paint: u8::from(selected && (focused || full)),
            align: 1,
            max_lines: 1,
            ..Command::default()
        })?;
        let mut hit = slot;
        if hit.w < 44 {
            hit.x -= (44 - hit.w) / 2;
            hit.w = 44;
        }
        if hit.h < 44 {
            hit.y -= (44 - hit.h) / 2;
            hit.h = 44;
        }
        hit.x = hit.x.clamp(0, (t.screen.w - hit.w).max(0));
        hit.y = hit.y.clamp(0, (t.screen.h - hit.h).max(0));
        // SDK edge snapping expands a touch target within twelve pixels of an edge.
        if hit.x < 12 {
            hit.w += hit.x;
            hit.x = 0;
        }
        if t.screen.w - hit.x - hit.w < 12 {
            hit.w = t.screen.w - hit.x;
        }
        if hit.y < 12 {
            hit.h += hit.y;
            hit.y = 0;
        }
        if t.screen.h - hit.y - hit.h < 12 {
            hit.h = t.screen.h - hit.y;
        }
        arena.hit(Interaction {
            rect: hit,
            action: 2,
            value: i32::from(i),
            generation: g,
            inputs: 1,
            flags: 0,
        })?;
    }
    arena.push(Command {
        rect: Rect {
            y: rect.y + rect.h - divider,
            h: divider,
            ..rect
        },
        ..Command::default()
    })?;
    Ok(band)
}
pub fn view(
    arena: &mut Arena<'_>,
    s: &State,
    l: Layout,
    r: &mut dyn Resources,
    active: &mut Tab,
    capacity: u16,
    g: u32,
) -> Result<(), Error> {
    l.theme.validate()?;
    if !s.valid()
        || !(0..=65536).contains(&active.0.selected)
        || !(0..=100).contains(&l.preview_percent)
        || l.full_slot > 1
        || l.side_padding < 0
        || l.preview_padding < 0
    {
        return Err(Error::Invalid);
    }
    let t = l.theme;
    let safe = t.safe;
    if l.bezel.x < 0
        || l.bezel.y < 0
        || l.bezel.w <= 0
        || l.bezel.w > t.screen.w
        || l.bezel.h < 0
        || l.bezel.h > t.screen.h
        || l.side_padding > safe.w / 2
        || l.tab_spacing > safe.w / 4
        || l.underline > t.tab_height
    {
        return Err(Error::Invalid);
    }
    let after = i32::from(safe.y)
        + i32::from(t.top_padding)
        + i32::from(t.header_height)
        + i32::from(t.spacing);
    let usable = i32::from(safe.y) + i32::from(safe.h) - after - i32::from(t.spacing);
    let preview = Rect {
        x: safe.x,
        y: i16n(after)?,
        w: safe.w,
        h: i16n(usable * i32::from(l.preview_percent) / 100)?,
    };
    if preview.h < 0 || after + i32::from(preview.h) > i32::from(safe.y) + i32::from(safe.h) {
        return Err(Error::Invalid);
    }
    arena.push(Command {
        kind: Kind::Clear as u8,
        paint: 1,
        rect: t.screen,
        ..Command::default()
    })?;
    resource(
        arena,
        Rect {
            x: safe.x,
            y: safe.y + t.top_padding,
            w: safe.w,
            h: t.header_height,
        },
        HEADER,
        g,
    )?;
    arena.push(Command {
        kind: Kind::Clip as u8,
        rect: preview,
        ..Command::default()
    })?;
    resource(arena, preview, PREVIEW, g)?;
    arena.push(Command {
        kind: Kind::Pop as u8,
        ..Command::default()
    })?;
    let y = preview.y + preview.h;
    let band = tabs(
        arena,
        s.tab,
        active.0.selected == 0,
        l,
        Rect { y, ..safe },
        r,
        g,
    )?;
    let top = y + band + t.spacing;
    let area = Rect {
        y: top,
        h: (safe.y + safe.h - top).max(0),
        ..safe
    };
    let style = t.style(Screen::Menu, area, r)?;
    let padding = if t.touch != 0 { 8 } else { 4 };
    let count = s.count() as u16;
    let mut content = Content::new(
        r,
        count,
        capacity,
        Screen::Menu,
        t.small_font,
        t.small_font,
        padding,
    );
    let mut nav = active.0;
    nav.selected -= 1;
    nav.active = -1;
    if nav.selected < 0 && nav.follow != 0 {
        nav.top = 0;
    }
    let next = list::view_rows(arena, nav, style, count, g, t.touch != 0, &mut content)?;
    resource(arena, t.screen, FOOTER, g)?;
    active.0 = next;
    active.0.selected += 1;
    Ok(())
}
// The shared compact hit sink stores row heights only when they differ.
pub type HitLayout = Hits;

pub trait Metrics {
    fn width(&self, h: u32, font: i32, bold: u8) -> i32;
    fn height(&self, h: u32, font: i32, bold: u8, lines: u8, w: i16) -> i32;
    fn line(&self, font: i32) -> i32;
}

struct Rows<'a, M> {
    state: &'a State,
    values: &'a Values,
    metrics: &'a M,
}
fn measured(n: i32) -> Result<i32, Error> {
    (0..=32767).contains(&n).then_some(n).ok_or(Error::Invalid)
}
impl<M: Metrics> Resources for Rows<'_, M> {
    fn window(&mut self, first: u16, requested: u16) -> Result<(), Error> {
        if requested == 0
            || requested > 64
            || i32::from(first) + i32::from(requested) > self.state.count()
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    fn row(&mut self, i: u16) -> Result<Row, Error> {
        let s = self.state;
        if i32::from(i) >= s.count() {
            return Err(Error::Invalid);
        }
        let h = u32::from(i) * 4 + 1;
        let mut r = Row {
            label: h,
            ..Default::default()
        };
        let i = i as usize;
        let toggle = match s.tab {
            0 if i != s.family as usize => None,
            1 if i != s.size as usize => None,
            2 if i == 3 => Some(i),
            3 if i < 4 => Some(i + 7),
            _ => {
                r.value = h + 2;
                None
            }
        };
        if let Some(index) = toggle {
            r.toggle = 1;
            r.checked = u8::from(self.values.fields[index] != 0);
        }

        Ok(r)
    }
    fn width(&mut self, h: u32, f: i32, b: u8) -> Result<i32, Error> {
        measured(self.metrics.width(h, f, b))
    }
    fn height(&mut self, h: u32, f: i32, b: u8, l: u8, w: i16) -> Result<i32, Error> {
        measured(self.metrics.height(h, f, b, l, w))
    }
    fn line(&mut self, f: i32) -> Result<i32, Error> {
        let n = self.metrics.line(f);
        (1..=8192).contains(&n).then_some(n).ok_or(Error::Invalid)
    }
}

/// A retry reuses the original values and viewport. The output slots are
/// shared with replay and are written only after the scene is complete.
#[inline(never)]
pub fn prepare(
    state: &State,
    layout: &Layout,
    values: &Values,
    metrics: &impl Metrics,
    commands: &mut [Command],
    next: &mut MaybeUninit<State>,
    hits: &mut MaybeUninit<Hits>,
) -> Result<u16, Error> {
    if !state.valid() || commands.len() > MAX_COMMAND_BYTES / 32 {
        return Err(Error::Invalid);
    }
    let generation = u32::from(state.tab) + 1;
    // A retry follows the active list. The other three tabs stay unchanged.
    let index = usize::from(state.tab);
    let mut active = state.tabs[index];
    for pass in 0..9 {
        let mut routing = Hits::new(1, generation);
        let mut arena = Arena::with_hit_sink(commands, &mut routing).map_err(|_| Error::Invalid)?;
        let mut rows = Rows {
            state,
            values,
            metrics,
        };
        view(
            &mut arena,
            state,
            *layout,
            &mut rows,
            &mut active,
            64,
            generation,
        )?;
        if active.0.follow != 0 && pass < 8 {
            continue;
        }
        let scene = arena
            .finish(Refresh::Fast, generation)
            .map_err(|_| Error::Invalid)?;
        let used = scene.commands.len() as u16;
        next.write(*state).tabs[index] = active;
        hits.write(routing);
        return Ok(used);
    }
    Err(Error::Invalid)
}
