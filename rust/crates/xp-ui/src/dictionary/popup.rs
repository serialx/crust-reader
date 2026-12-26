#![forbid(unsafe_code)]
use super::view::MESSAGE;
use crate::{
    model::Metrics,
    scene::{Arena, Command, Error, Kind, Rect},
};
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Lookup {
    pub since: u32,
    pub message: u16,
    pub pending: u8,
    pub popup: u8,
}
pub const LOOKING: u16 = 0;
pub const INDEXING: u16 = 1;
pub const NOT_FOUND: u16 = 2;
pub const LOW_MEMORY: u16 = 3;
pub const READ_FAILED: u16 = 4;
pub const DECOMPRESS: u16 = 5;
pub const ERROR: u16 = 6;
impl Lookup {
    pub fn new() -> Self {
        Self {
            message: LOOKING,
            pending: 1,
            popup: 1,
            ..Self::default()
        }
    }
    pub fn result(&mut self, opened: bool, index: u8, result: u8, found: bool, now: u32) {
        if found {
            self.popup = 0;
            return;
        }
        self.since = now;
        self.popup = 3;
        self.message = if !opened {
            match index {
                1 => LOW_MEMORY,
                2 => READ_FAILED,
                _ => ERROR,
            }
        } else {
            match result {
                2 => LOW_MEMORY,
                3 => DECOMPRESS,
                4 => READ_FAILED,
                _ => {
                    self.popup = 2;
                    NOT_FOUND
                }
            }
        };
    }
    pub fn expired(&self, now: u32) -> bool {
        self.popup >= 2 && now.wrapping_sub(self.since) >= 1500
    }
    pub fn expired_result(&self, now: u32) -> Option<bool> {
        self.expired(now).then_some(self.popup == 3)
    }
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Layout {
    pub screen: Rect,
    pub font: i32,
    pub margin_x: i16,
    pub margin_y: i16,
    pub frame: i16,
    pub radius: i16,
    pub text_y: i16,
    pub top_ratio: f32,
    pub bold: u8,
    pub inverted: u8,
    pub reserved: [u8; 2],
}
pub fn view(
    layout: &Layout,
    text: &[u8],
    metrics: &mut dyn Metrics,
    arena: &mut Arena<'_>,
) -> Result<(), Error> {
    let width = metrics.width(layout.font, text, layout.bold);
    let height = metrics.line_height(layout.font);
    if width < 0 || height <= 0 || !layout.top_ratio.is_finite() {
        return Err(Error::Invalid);
    }
    let bounds = layout.bounds(width, height);
    for layer in layout.body(bounds) {
        let Bounds { x, y, w, h } = layer.bounds;
        i16::try_from(x).map_err(|_| Error::Invalid)?;
        i16::try_from(y).map_err(|_| Error::Invalid)?;
        i16::try_from(w).map_err(|_| Error::Invalid)?;
        i16::try_from(h).map_err(|_| Error::Invalid)?;
        arena.push(layer.command())?;
    }
    let (x, y) = layout.text_origin(bounds);
    arena.push(Command {
        kind: Kind::TextHandle as u8,
        resource: MESSAGE,
        generation: 1,
        rect: Rect {
            x: x as i16,
            y: y as i16,
            w: width as i16,
            h: height as i16,
        },
        font: layout.font,
        style: layout.bold,
        paint: u8::from(layout.inverted == 0),
        ..Command::default()
    })
}

/// Keep measured coordinates wide until the scene checks them or the raster narrows them.
#[derive(Clone, Copy)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Bounds {
    pub fn as_rect(self) -> Rect {
        Rect {
            x: self.x as i16,
            y: self.y as i16,
            w: self.w as i16,
            h: self.h as i16,
        }
    }
}

pub struct Layer {
    bounds: Bounds,
    radius: i16,
    paint: u8,
}

impl Layer {
    pub fn command(self) -> Command {
        Command {
            kind: Kind::Fill as u8,
            rect: self.bounds.as_rect(),
            radius: self.radius as u8,
            paint: self.paint,
            ..Command::default()
        }
    }
}

impl Layout {
    #[inline]
    pub fn bounds(&self, text_width: i32, text_height: i32) -> Bounds {
        let w = text_width + i32::from(self.margin_x) * 2;
        let h = text_height + i32::from(self.margin_y) * 2;
        Bounds {
            x: (i32::from(self.screen.w) - w) / 2,
            y: (f32::from(self.screen.h) * self.top_ratio) as i32,
            w,
            h,
        }
    }

    #[inline]
    pub fn body(&self, bounds: Bounds) -> [Layer; 2] {
        let frame = i32::from(self.frame);
        let rounded = self.radius > 0;
        [
            Layer {
                bounds: Bounds {
                    x: bounds.x - frame,
                    y: bounds.y - frame,
                    w: bounds.w + 2 * frame,
                    h: bounds.h + 2 * frame,
                },
                radius: if rounded { self.radius + self.frame } else { 0 },
                paint: u8::from(rounded),
            },
            Layer {
                bounds,
                radius: self.radius,
                paint: u8::from(!rounded),
            },
        ]
    }

    pub fn text_origin(&self, bounds: Bounds) -> (i32, i32) {
        (
            bounds.x + i32::from(self.margin_x),
            bounds.y + i32::from(self.margin_y) + i32::from(self.text_y),
        )
    }

    #[inline]
    pub fn progress(
        &self,
        r: Rect,
        height: i16,
        percent: i32,
        clamp: bool,
    ) -> Option<(Bounds, i32)> {
        let h = i32::from(height);
        let w = i32::from(r.w) - i32::from(self.margin_x) * 2;
        if w <= 0 || h <= 0 {
            return None;
        }
        let x = i32::from(r.x) + (i32::from(r.w) - w) / 2;
        let y = i32::from(r.y) + i32::from(r.h) - i32::from(self.margin_y) / 2 - h / 2 - 1;
        let percent = if clamp {
            percent.clamp(0, 100)
        } else {
            percent
        };
        Some((Bounds { x, y, w, h }, w.wrapping_mul(percent) / 100))
    }
}
