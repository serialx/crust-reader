#![forbid(unsafe_code)]
//! Sleep owns one detached recipe across the outgoing activity's teardown.
//! The second paint may need to reopen a page after its first pixels are gone.
use super::{SleepPlan, SleepRoute};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capture {
    Once,
    Repeat,
    Quick,
}

impl Capture {
    pub fn from_plan(plan: &SleepPlan) -> Self {
        if plan.route == SleepRoute::Quick as u8 {
            Self::Quick
        } else if plan.preserve_frame != 0 {
            Self::Repeat
        } else {
            Self::Once
        }
    }

    pub fn accepts_generation(self, saved: u32, reopened: u32) -> bool {
        self == Self::Quick || saved == reopened
    }
}

/// Opaque identity only. Never dereference a previous owner after teardown.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Source {
    pub owner: *const (),
    pub replay: *const (),
}

pub trait Recipe {
    type Pixels;

    /// Native detached images can be lazy even on their first use.
    fn prepare_existing(_pixels: &mut Self::Pixels) -> bool {
        true
    }
    /// Reopen with the original orientation and frozen status, before transfer.
    fn rebuild(&mut self) -> Option<Self::Pixels>;
    /// Shared reader images keep their frozen page but release the strip.
    /// Other recipes discard all physical data before opening artwork.
    fn release_pixels(&mut self, pixels: Self::Pixels) {
        drop(pixels);
    }
    /// No allocation or storage reads during transfer.
    fn band(pixels: &mut Self::Pixels, first: i32, count: i32) -> Option<&[u8]>;
}

pub enum Rows<R: Recipe> {
    Empty,
    Fixed(R::Pixels),
    Repeatable {
        // Drop the physical rows before their backing operands.
        pixels: Option<R::Pixels>,
        recipe: R,
    },
}

impl<R: Recipe> Default for Rows<R> {
    fn default() -> Self {
        Self::Empty
    }
}

impl<R: Recipe> Rows<R> {
    /// Lists and keyboards must reproduce their receipt while the original owner is live.
    pub fn prepared(mut recipe: R) -> Option<Self> {
        let pixels = recipe.rebuild()?;
        Some(Self::Repeatable {
            pixels: Some(pixels),
            recipe,
        })
    }

    pub fn prepare(&mut self) -> bool {
        match self {
            Self::Empty => false,
            Self::Fixed(pixels)
            | Self::Repeatable {
                pixels: Some(pixels),
                ..
            } => {
                let ready = R::prepare_existing(pixels);
                if !ready {
                    self.reset();
                }
                ready
            }
            Self::Repeatable { recipe, pixels } => {
                *pixels = recipe.rebuild();
                if pixels.is_none() {
                    self.reset();
                    return false;
                }
                true
            }
        }
    }

    pub fn band(&mut self, first: i32, count: i32) -> Option<&[u8]> {
        let pixels = match self {
            Self::Empty => return None,
            Self::Fixed(pixels) => pixels,
            Self::Repeatable { pixels, .. } => pixels.as_mut()?,
        };
        R::band(pixels, first, count)
    }

    /// The popup inverts only a present background. An unavailable source
    /// always produces white, including while leaving inverted mode.
    pub fn message_band(&mut self, first: i32, count: i32, dest: &mut [u8], invert: bool) -> bool {
        if matches!(self, Self::Empty) {
            dest.fill(0xff);
            return true;
        }
        let Some(source) = self.band(first, count).filter(|s| s.len() == dest.len()) else {
            return false;
        };
        if invert {
            for (to, from) in dest.iter_mut().zip(source) {
                *to = !*from;
            }
        } else {
            dest.copy_from_slice(source);
        }
        true
    }

    pub fn reset(&mut self) {
        *self = Self::Empty;
    }

    /// Give the pixels back, but keep the recipe for another picture.
    pub fn park(&mut self) {
        if let Self::Repeatable { pixels, recipe } = self {
            if let Some(old) = pixels.take() {
                recipe.release_pixels(old);
            }
        }
    }

    pub fn release_pixels_into(&mut self, background: &mut Self) {
        if let Self::Repeatable { pixels, recipe } = self {
            if let Some(old) = pixels.take() {
                recipe.release_pixels(old);
            }
            core::mem::swap(self, background);
        }
    }
}
