//! The framebuffer boards hold the original decoder through all gray passes.
//! Only PNG reopens the selected file for each pass.
use super::*;
use art::{
    files::Files, Bitmap, Buffered, Foreground, Framebuffer, Paint, Plane, Refused, Surface,
};
use card::{Card, File};
extern "C" {
    fn xp_native_sleep_invert();
    fn xp_native_sleep_popup(preserve: bool);
    fn xp_native_sleep_icon(moon: bool, x: i32, y: i32);
    fn xp_native_sleep_rewind(bitmap: Raw) -> bool;
    fn xp_native_sleep_draw(
        bitmap: Raw,
        x: i32,
        y: i32,
        crop_x: f32,
        crop_y: f32,
        preserve: bool,
    ) -> bool;
    fn xp_native_sleep_pixel(x: i32, y: i32, black: bool);
    fn xp_native_sleep_absolute() -> bool;
}
#[cfg(not(feature = "display-uc8253"))]
pub(super) struct NoMoon;
#[cfg(not(feature = "display-uc8253"))]
impl sleep::Moon for NoMoon {
    fn logical_band(&mut self, _: usize, _: usize) -> Option<&[u8]> {
        None
    }
}

pub(super) fn invert() {
    unsafe { xp_native_sleep_invert() }
}
pub(super) fn popup(preserve: bool) {
    unsafe { xp_native_sleep_popup(preserve) }
}
pub(super) fn boot(d: &Device, moon: bool) -> bool {
    let mut commands = [Command::default(); 4];
    let layout = startup::layout(d.app, 1);
    let commands = if moon {
        let Some(c) = d.moon_command() else {
            return false;
        };
        commands[0] = c;
        &commands[..1]
    } else {
        let Some(scene) =
            (Boot::Sleep { dark: false }).build(layout, &mut commands, |h, f, s| d.width(h, f, s))
        else {
            return false;
        };
        scene.commands
    };
    for c in commands {
        if c.kind == xp_ui::scene::Kind::Clear as u8 {
            d.physical(Kind::Clear, 0, 255);
        } else if c.kind == xp_ui::scene::Kind::Bitmap as u8 {
            unsafe { xp_native_sleep_icon(moon, c.rect.x.into(), c.rect.y.into()) }
        } else {
            unsafe { app::text_paint::paint(c, layout.screen, d.label(c.resource)) }
        }
    }
    true
}
#[derive(Clone, Copy)]
struct Canvas<'a, 'b> {
    device: &'a Device<'b>,
    screen: art::Screen,
}
struct Pass<'a, 'b, 'c> {
    canvas: Canvas<'a, 'b>,
    layer: Foreground<'c, File>,
    cover: Option<&'c mut File>,
    preserve: bool,
}
impl Surface<File> for Canvas<'_, '_> {
    fn foreground<'a>(&'a mut self, layer: Foreground<'a, File>, _: bool) -> impl Buffered + 'a
    where
        File: 'a,
    {
        Pass {
            canvas: *self,
            layer,
            cover: None,
            preserve: true,
        }
    }
}
impl Framebuffer<File> for Canvas<'_, '_> {
    fn bitmap<'a>(&'a mut self, file: &'a mut File) -> impl Buffered + Surface<File> + 'a
    where
        File: 'a,
    {
        Pass {
            canvas: *self,
            layer: Foreground::Regular(file),
            cover: None,
            preserve: false,
        }
    }
}
impl Surface<File> for Pass<'_, '_, '_> {
    fn foreground<'a>(&'a mut self, layer: Foreground<'a, File>, gray: bool) -> impl Buffered + 'a
    where
        File: 'a,
    {
        let cover = match &mut self.layer {
            Foreground::Regular(f) if gray => Some(&mut **f),
            _ => None,
        };
        Pass {
            canvas: self.canvas,
            layer,
            cover,
            preserve: true,
        }
    }
}
impl art::Transfer for Pass<'_, '_, '_> {
    fn half(&mut self) {
        self.canvas.device.transfer(sleep::Transfer::Half)
    }
    fn base(&mut self, mode: art::Base) -> bool {
        self.canvas.device.base(mode)
    }
    fn copy(&mut self, plane: Plane) {
        self.canvas.device.copy(plane)
    }
    fn display_gray(&mut self) {
        self.canvas.device.physical(Kind::GrayDisplay, 0, 0);
    }
}
fn draw(screen: art::Screen, file: &File, preserve: bool) -> Paint {
    let h = file.header();
    let p = xp_ui::boot::placement(h.width, h.height, screen.width, screen.height, screen.crop);
    unsafe { xp_native_sleep_draw(file.bitmap, p.x, p.y, p.crop_x, p.crop_y, preserve) }
        .then_some(())
        .ok_or(Refused)
}
fn rewind(file: &File) -> Paint {
    unsafe { xp_native_sleep_rewind(file.bitmap) }
        .then_some(())
        .ok_or(Refused)
}
impl Buffered for Pass<'_, '_, '_> {
    fn blank(&mut self) {
        sleep::blank(self.canvas.device);
    }
    fn clean(&mut self) {
        self.canvas.device.transfer(if facts().metalio {
            sleep::Transfer::Full
        } else {
            sleep::Transfer::Half
        })
    }
    fn clean_before_absolute(&mut self) {
        if facts().metalio {
            self.clean()
        }
    }
    fn clear(&mut self, white: bool) {
        self.canvas
            .device
            .physical(Kind::Clear, 0, if white { 255 } else { 0 });
    }
    fn invert(&mut self) {
        invert()
    }
    fn store_bw(&mut self) -> bool {
        self.canvas.device.physical(Kind::StoreBw, 0, 0) != 0
    }
    fn restore_bw(&mut self) {
        self.canvas.device.physical(Kind::RestoreBw, 0, 0);
    }
    fn mode(&mut self, plane: Plane) {
        self.canvas.device.physical(Kind::Mode, plane as u8, 0);
    }
    fn rewind_bitmap(&mut self) -> Paint {
        if let Foreground::Regular(file) = &self.layer {
            rewind(file)
        } else {
            Err(Refused)
        }
    }
    fn rewind_cover(&mut self) -> Paint {
        rewind(self.cover.as_deref().ok_or(Refused)?)
    }
    fn draw_cover(&mut self) -> Paint {
        draw(
            self.canvas.screen,
            self.cover.as_deref().ok_or(Refused)?,
            false,
        )
    }
    fn draw(&mut self, plane: Plane) -> Paint {
        match &mut self.layer {
            Foreground::Regular(file) => draw(self.canvas.screen, file, self.preserve),
            Foreground::Alpha(alpha) => unsafe {
                alpha.draw(
                    self.canvas.screen,
                    plane,
                    xp_native_sleep_absolute(),
                    |x, y, b| xp_native_sleep_pixel(x, y, b),
                )
            },
            Foreground::Png(path, png) => {
                let card = Card(self.canvas.device.app);
                let mut file = card.open(path).ok_or(Refused)?;
                unsafe { png.buffered(&card.png(&mut file)?) }
            }
        }
    }
}
pub(super) fn wallpaper(device: &Device, screen: art::Screen, panel: &art::Panel) -> bool {
    art::Artwork {
        card: &Card(device.app),
        scratch: &mut Scratch::default(),
        out: &mut Canvas { device, screen },
        screen,
        panel,
    }
    .buffered_wallpaper()
}
pub(super) fn overlay(device: &Device, screen: art::Screen, panel: &art::Panel) -> bool {
    art::Artwork {
        card: &Card(device.app),
        scratch: &mut Scratch::default(),
        out: &mut Canvas { device, screen },
        screen,
        panel,
    }
    .buffered_overlay()
}
pub(super) fn cover(
    device: &Device,
    screen: art::Screen,
    panel: &art::Panel,
    path: &CStr,
    overlay: bool,
) -> art::Cover {
    art::Artwork {
        card: &Card(device.app),
        scratch: &mut Scratch::default(),
        out: &mut Canvas { device, screen },
        screen,
        panel,
    }
    .buffered_book(path, overlay)
}
