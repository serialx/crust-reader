//! Transparent PNG on X3 and X4. Finish each read before giving the panel the bus.
#![forbid(unsafe_code)]
use super::*;
use art::{
    files::{self, Files},
    Bands as _, Input, Picture as _, Reason, Scratch as _, Transfer as _,
};
use sleep::FrameFile as _;
use xp_core::image::overlay as ov;

// Leave room for PNG row buffers, card handles and allocator overhead
// beyond the decoder window and workspace, even after dropping the page.
const CONVERSION_RESERVE: usize = 24_576;

fn read(file: &mut card::File, buf: &mut [u8]) -> ov::Result<()> {
    (file.read(buf) == buf.len())
        .then_some(())
        .ok_or(ov::Error::Io)
}

#[inline(never)]
fn identify(card: &card::Card<'_>, path: &CStr, crop: bool) -> Option<ov::Key> {
    let mut file = card.open(path)?;
    let (size, modified) = file.identity();
    let size = size.try_into().ok()?;
    let source_crc = ov::fingerprint(size, |offset, buf| {
        if !file.seek(offset) {
            return Err(ov::Error::Io);
        }
        read(&mut file, buf)
    })
    .ok()?;
    let panel = geometry();
    Some(ov::Key {
        width: panel.width as u16,
        height: panel.height as u16,
        orientation: facts().orientation,
        crop,
        path_hash: card.hash(path.to_bytes()),
        size,
        modified,
        source_crc,
    })
}

fn current(card: &card::Card<'_>, path: &CStr, key: ov::Key) -> bool {
    let mut header = [0; 32];
    card.open(path).is_some_and(|mut file| {
        file.identity().0 == 36 + key.width as usize / 8 * 3 * key.height as usize
            && read(&mut file, &mut header).is_ok()
            && key.header() == Ok(header)
    })
}

impl Artwork<'_, '_> {
    #[inline(never)]
    pub(in crate::app::sleep_device) fn overlay(
        &mut self,
        screen: art::Screen,
        panel: &art::Panel,
        invert: bool,
        mut standby: Option<&mut Installed<Scene>>,
    ) -> bool {
        let mut failed = false;
        let selected = files::paint(
            &card::Card(self.out.device.app),
            files::Kind::Overlay,
            |path| {
                if !files::png(path.to_bytes()) {
                    if self.draw(screen, panel).layer(path, None, invert).is_ok() {
                        return true;
                    }
                } else if let Some(result) = self.try_png(path, screen, panel, invert, &mut standby)
                {
                    // Selection is final even if conversion or the second read fails.
                    if let Err(reason) = result {
                        self.scratch.because(reason);
                        self.scratch.left_out(Some(path));
                        failed = true;
                    }
                    return true;
                }
                self.scratch.left_out(Some(path));
                false
            },
        );
        if !selected {
            self.scratch.left_out(None)
        }
        selected && !failed
    }

    // Keep the PNG probe and identity off the BMP row and logging stack.
    #[inline(never)]
    fn try_png(
        &mut self,
        path: &CStr,
        screen: art::Screen,
        panel: &art::Panel,
        invert: bool,
        standby: &mut Option<&mut Installed<Scene>>,
    ) -> Option<Result<(), Reason>> {
        let png = art::probe(&self.card, screen, path, &mut self.scratch).ok()?;
        let key = identify(&self.card, path, screen.crop)?;
        let mode = if panel.ssd && panel.absolute {
            Base::Absolute
        } else if !panel.ssd && panel.direct {
            Base::Direct
        } else if panel.ultra_x4 && !panel.inverted {
            Base::Half
        } else {
            return Some(Err(Reason::Panel));
        };
        Some(self.cached(path, key, &png, invert, standby.take(), mode))
    }

    #[inline(never)]
    fn cached(
        &mut self,
        path: &CStr,
        key: ov::Key,
        png: &art::Png,
        invert: bool,
        standby: Option<&mut Installed<Scene>>,
        mode: Base,
    ) -> Result<(), Reason> {
        if !self.out.has_background() {
            return Err(Reason::Page);
        }
        let names = art::Paths::named(key.path_hash, "ovl").map_err(|_| Reason::CacheWrite)?;
        let name = names.final_name();
        if !current(&self.card, name, key) {
            self.convert(path, key, png, &names)?;
        }
        self.out.prepare_background().map_err(|_| Reason::Page)?;
        let rows = self.out.previous.take().ok_or(Reason::Page)?;
        let bitmap = ov::Plane::capture(key, |y, n, dst| {
            let src = rows.band(y as i32, n as i32).ok_or(ov::Error::Page)?;
            dst.copy_from_slice(src);
            if invert {
                for b in dst {
                    *b = !*b;
                }
            }
            Ok(())
        });
        rows.reset();
        self.out.device.release_fonts();
        let bitmap = bitmap.map_err(|e| {
            if e == ov::Error::Page {
                Reason::Page
            } else {
                Reason::Memory
            }
        })?;
        let mut file = self.card.open(name).ok_or(Reason::CacheRead)?;
        let result = self.out.show(&mut file, bitmap, standby, mode);
        drop(file);
        if result == Err(Reason::CacheRead) {
            self.card.remove(name)
        }
        result
    }

    #[inline(never)]
    fn convert(
        &mut self,
        path: &CStr,
        key: ov::Key,
        png: &art::Png,
        names: &art::Paths,
    ) -> Result<(), Reason> {
        let temp = names.temporary();
        for limit in [4, 8] {
            if limit == 8 {
                self.out.reset_background();
                self.out.device.release_fonts();
            }
            for passes in 1..=limit {
                let payload = (key.height as usize).div_ceil(passes) * (key.width as usize / 8 * 3);
                if crate::font_sd::heap_caps_get_free_size(1 << 11)
                    < payload + 39_560 + CONVERSION_RESERVE
                {
                    continue;
                }
                let mut out = self.card.create(temp).ok_or(Reason::CacheWrite)?;
                let result = ov::convert(
                    key,
                    payload,
                    |slice| {
                        self.scratch.because(Reason::Unreadable);
                        // Do not carry the decoder frame into the HAL open-error path.
                        let file = self.card.open(path).ok_or(ov::Error::Decode)?;
                        art::decode(
                            &self.card,
                            file,
                            png,
                            art::Destination::Slice(slice),
                            &mut self.scratch,
                        )
                        .map_err(|_| {
                            if self.scratch.why == Reason::Memory {
                                ov::Error::Memory
                            } else {
                                ov::Error::Decode
                            }
                        })
                    },
                    |buf| {
                        (out.write(buf) == buf.len())
                            .then_some(())
                            .ok_or(ov::Error::Io)
                    },
                );
                let closed = out.close();
                if result.is_ok() && closed {
                    let name = names.final_name();
                    if self.card.exists(name) {
                        self.card.remove(name)
                    }
                    if self.card.rename(temp, name) {
                        return if limit == 4 {
                            Ok(())
                        } else {
                            Err(Reason::CachedOnly)
                        };
                    }
                }
                self.card.remove(temp);
                if !closed || result != Err(ov::Error::Memory) {
                    return Err(if result == Err(ov::Error::Decode) {
                        Reason::Unreadable
                    } else {
                        Reason::CacheWrite
                    });
                }
            }
        }
        Err(Reason::Memory)
    }
}

#[inline(never)]
fn compose(file: &mut card::File, bitmap: ov::Plane, pass: ov::Pass) -> Result<ov::Ready, Reason> {
    if !file.seek(0) {
        return Err(Reason::CacheRead);
    }
    bitmap
        .compose(pass, file.identity().0, |buf| read(file, buf))
        .map_err(|e| {
            if e == ov::Error::Memory {
                Reason::Memory
            } else {
                Reason::CacheRead
            }
        })
}

impl Output<'_, '_> {
    #[inline(never)]
    fn show(
        &mut self,
        file: &mut card::File,
        bitmap: ov::Plane,
        standby: Option<&mut Installed<Scene>>,
        mode: Base,
    ) -> Result<(), Reason> {
        let mixed = mode == Base::Half;
        let first = compose(
            file,
            bitmap,
            if mixed { ov::Pass::Base } else { ov::Pass::Low },
        )?;
        let (page, _) = target().ok_or(Reason::Panel)?;
        // A parked fallback is never called while this source is installed.
        // Redraw its first strip if it becomes active again.
        let shared = standby
            .and_then(Installed::idle)
            .map_or(ptr::null_mut(), |plain| {
                plain.first = false;
                plain.source.source.scratch
            });
        let image = Image {
            picture: Picture::Cached(Some(first)),
            previous: ptr::null_mut(),
            absolute: !mixed,
            invert: false,
            pass: Plane::Lsb as u8,
        };
        let mut f = Frame::new(
            self.device.app,
            page.glyphs,
            image,
            shared,
            false,
            image_feed,
            Some(image_plane),
        )
        .ok_or(Reason::Memory)?;
        // A plane descriptor without a mask painter is the prepared X4 feed.
        if mixed {
            f.source.paint_plane = None;
        }
        f.first = false;
        let mut installed = f.install(self.device.app).ok_or(Reason::Panel)?;
        if !self.base(mode) {
            return Err(Reason::Panel);
        }
        // Every read completes between synchronous bus operations. In the
        // combined mode the controller needs base before and after L and H.
        if mixed {
            installed.prepare(file, ov::Pass::Low)?;
        }
        self.copy(Plane::Lsb);
        installed.prepare(
            file,
            if mixed {
                ov::Pass::MixedHigh
            } else {
                ov::Pass::High
            },
        )?;
        self.copy(Plane::Msb);
        if mixed {
            installed.prepare(file, ov::Pass::Base)?;
        }
        self.display_gray();
        Ok(())
    }
}

impl Installed<Image> {
    fn prepare(&mut self, file: &mut card::File, pass: ov::Pass) -> Result<(), Reason> {
        let frame = self.idle().ok_or(Reason::Panel)?;
        let Picture::Cached(active) = &mut frame.content.picture else {
            return Err(Reason::Panel);
        };
        let bitmap = active.take().ok_or(Reason::Panel)?.reuse();
        *active = Some(compose(file, bitmap, pass)?);
        Ok(())
    }
}
