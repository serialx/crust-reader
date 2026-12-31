#![allow(unsafe_code)]
use super::{
    selection_owned::{Footnote, FootnoteFrame},
    selection_scene,
};
use crate::app::{abi, epub::abi::XpEpubLeaves, resources::Buffer};
use xp_core::i18n::ids::*;
use xp_ui::{
    model::{Effect, EffectKind, Input, BACK},
    reader_chrome,
    scene::{Arena, Command, Error, Kind, Rect, Refresh},
};

#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    not(feature = "app-test")
))]
const SOURCE_BACKED: i32 = -2;

#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    not(feature = "app-test")
))]
#[derive(Default, Copy, Clone)]
pub(super) struct Layout {
    pub width: i16,
    pub height: i16,
    pub font: i32,
}

#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    not(feature = "app-test")
))]
pub(super) struct Marker {
    pub layout: Layout,
    pub margins: [i32; 2],
    pub link: Option<Rect>,
}
#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    not(feature = "app-test")
))]
impl Marker {
    pub(super) unsafe fn paint(&self, services: &abi::Resources) -> Result<(), Error> {
        if let Some(link) = self.link {
            let mut commands = [Command::default(); 2];
            let mut arena = Arena::new(&mut commands, &mut [], &mut [])?;
            reader_chrome::footnote_view(
                &mut arena,
                Rect {
                    x: 0,
                    y: 0,
                    w: self.layout.width,
                    h: self.layout.height,
                },
                link,
                self.margins[0] as i16,
                self.margins[1] as i16,
            )?;
            selection_scene::paint(
                services,
                arena.finish(Refresh::None, 1)?.commands,
                &selection_scene::empty(),
            )?;
        }
        Footnote::hints(services, crate::app::app().ok_or(Error::Invalid)?.epub);
        Ok(())
    }
}
impl Footnote {
    /// Entry is serialized against render and exit by the caller.
    pub(super) unsafe fn enter(&self, services: &'static abi::Resources) {
        // Optional pixel backing only; selection text always borrows the Page.
        unsafe {
            (*self.frame.get()).snapshot = Buffer::allocate(services, abi::MEMORY_DEFAULT, 4096)
        };
    }

    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    pub(super) unsafe fn enter_from_page(&self, leaves: &XpEpubLeaves) -> bool {
        use crate::app::epub::render_resources::physical::{Physical, Query};
        if leaves.query(Query::UsesBandPath) == 0 {
            return false;
        }
        (*self.frame.get()).snapshot_index = SOURCE_BACKED;
        true
    }

    pub(super) fn input(&self, input: Input) -> super::input::Update {
        self.model.with(|model| {
            let admission = model.gate.input(&input);
            super::input::Update {
                effect: if admission.consume {
                    Effect {
                        kind: if admission.retry && input.released & BACK != 0 {
                            EffectKind::Cancel as u8
                        } else {
                            EffectKind::None as u8
                        },
                        ..Default::default()
                    }
                } else {
                    model.state.update(input, self.count)
                },
                retry: admission.retry,
                haptic: false,
                long_haptic: false,
            }
        })
    }

    /// Caller holds the render lock. All page loans end before return.
    pub(super) unsafe fn render(
        &self,
        services: &'static abi::Resources,
        leaves: &XpEpubLeaves,
        screen: Rect,
        font: i32,
    ) -> Result<(), Error> {
        self.forget_source();
        unsafe {
            (*self.frame.get()).rendering_selected = self.model.with(|model| model.state.selected)
        };
        let result = unsafe { self.draw(services, leaves, screen, font) };
        self.model.with(|model| {
            model.ready = result.is_ok();
            if result.is_err() {
                #[cfg(all(
                    feature = "display-uc8253",
                    not(feature = "reader-strips"),
                    not(feature = "app-test")
                ))]
                if unsafe { (*self.frame.get()).snapshot_index } == SOURCE_BACKED {
                    model.gate.reject_until_input();
                    return;
                }
                model.gate.reject();
            } else {
                model.gate.publish(true);
            }
        });
        result
    }

    pub(super) unsafe fn hints(services: &abi::Resources, leaves: &XpEpubLeaves) {
        let labels = [
            STR_BACK,
            STR_OPEN,
            STR_DIR_LEFT,
            STR_DIR_RIGHT,
            STR_DIR_UP,
            STR_DIR_DOWN,
        ]
        .map(|id| unsafe { services.translate(id) });
        unsafe {
            leaves
                .child_selection_physical
                .draw_directions(services, &labels)
        };
    }

    unsafe fn draw(
        &self,
        services: &'static abi::Resources,
        leaves: &XpEpubLeaves,
        screen: Rect,
        font: i32,
    ) -> Result<(), Error> {
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            not(feature = "app-test")
        ))]
        if (*self.frame.get()).snapshot_index == SOURCE_BACKED {
            let highlight = || {
                if self.count == 0 {
                    return Ok(Rect::default());
                }
                // SAFETY: this synchronous callback ends before the frame is published.
                let frame = unsafe { &mut *self.frame.get() };
                self.highlight::<false>(frame, services, leaves, screen)?;
                Ok(frame.region.snapshot)
            };
            if super::lookup_bands::footnote(
                services,
                leaves,
                self.page.borrow().arena(),
                font,
                self.margins,
                highlight,
                || Self::hints(services, leaves),
            )
            .is_some()
            {
                (*self.frame.get()).region.shown = Layout {
                    width: screen.w,
                    height: screen.h,
                    font,
                };
                super::lookup_bands::publish_footnote(self);
                return Ok(());
            }
            (*self.frame.get()).snapshot_index = SOURCE_BACKED;
            return Err(Error::Capacity);
        }
        // SAFETY: RenderLock excludes replay and input uses the model. The
        // buffered path reborrows this frame for each synchronous highlight.
        let frame = unsafe { &mut *self.frame.get() };
        if frame.snapshot_index >= 0
            && self.count != 0
            && frame.rendering_selected != frame.snapshot_index
        {
            if let Some(snapshot) = &frame.snapshot {
                snapshot.write(frame.region.snapshot, 0, 4096);
            }
            // A failed differential snapshot follows native full-page repaint.
            let differential = unsafe { self.highlight::<true>(frame, services, leaves, screen) };
            if differential.is_err() {
                self.model.with(|model| model.gate.reject());
            }
            if differential.unwrap_or(false) {
                unsafe {
                    Self::hints(services, leaves);
                    (services.refresh)(Refresh::Fast as u8)
                };
                return Ok(());
            }
        }
        frame.commands[0] = Command {
            kind: Kind::Clear as u8,
            ..Default::default()
        };
        selection_scene::paint(services, &frame.commands[..1], &selection_scene::empty())?;
        self.page
            .borrow()
            .paint(leaves, font, self.margins[0], self.margins[1]);
        if self.count != 0 {
            unsafe { self.highlight::<true>(frame, services, leaves, screen) }?;
        }
        unsafe {
            Self::hints(services, leaves);
            (services.refresh)(Refresh::Fast as u8)
        };
        Ok(())
    }

    unsafe fn highlight<const SAVE: bool>(
        &self,
        frame: &mut FootnoteFrame,
        services: &abi::Resources,
        leaves: &XpEpubLeaves,
        screen: Rect,
    ) -> Result<bool, Error> {
        let [link_index, _] = self.links[frame.rendering_selected as usize];
        let view = self.page.view();
        let link = view.link(link_index).map_err(|_| Error::Invalid)?;
        let mut arena = Arena::new(&mut frame.commands, &mut [], &mut [])?;
        let rect = reader_chrome::footnote_view(
            &mut arena,
            screen,
            Rect {
                x: link.x,
                y: link.y,
                w: link.width,
                h: link.height,
            },
            self.margins[0] as i16,
            self.margins[1] as i16,
        );
        let Ok(rect) = rect else {
            unsafe {
                leaves.log_line(
                    1,
                    abi::Text::from_bytes(b"RUI"),
                    abi::Text::from_bytes(b"Cannot build footnote highlight"),
                )
            };
            frame.snapshot_index = -1;
            return Err(Error::Invalid);
        };
        let scene = arena.finish(Refresh::None, 1)?;
        let saved = SAVE
            && rect.w > 0
            && rect.h > 0
            && frame
                .snapshot
                .as_mut()
                .is_some_and(|snapshot| snapshot.read(rect, 0, 4096));
        frame.region.snapshot = rect;
        if SAVE {
            frame.snapshot_index = if saved { frame.rendering_selected } else { -1 };
        }
        if selection_scene::paint(services, scene.commands, &selection_scene::empty()).is_err() {
            unsafe {
                leaves.log_line(
                    1,
                    abi::Text::from_bytes(b"RUI"),
                    abi::Text::from_bytes(b"Invalid footnote highlight"),
                )
            };
            frame.snapshot_index = -1;
            return Err(Error::Invalid);
        }
        Ok(saved)
    }
}

impl Footnote {
    #[inline(never)]
    pub(super) unsafe fn activity_input(
        &self,
        parent: &crate::app::epub::EpubSession,
        input: &Input,
    ) -> bool {
        let update = self.input(*input);
        if update.retry || update.effect.invalidate != 0 {
            parent.request_update();
        }
        let result = match update.effect.kind {
            kind if kind == EffectKind::Cancel as u8 => None,
            kind if kind == EffectKind::Activate as u8 => {
                let _access = parent.lock_resources();
                if self.model.with(|model| model.gate.failed()) {
                    parent.request_update();
                    return false;
                }
                if self.count == 0 {
                    return false;
                }
                let Some(href) = self.selection(update.effect.value as usize) else {
                    parent.request_update();
                    return false;
                };
                Some(href)
            }
            _ => return false,
        };
        unsafe {
            *self.result.get() = Some(super::child_result::ReaderChildResult::Footnote(result))
        };
        true
    }
}

impl Footnote {
    // Keep screen-specific sampling and scratch out of the shared child frame.
    #[inline(never)]
    pub(super) unsafe fn activity_render(&self, parent: &crate::app::epub::EpubSession) -> bool {
        let geometry = unsafe { (parent.runtime.display_geometry)() };
        let screen = xp_ui::scene::Rect {
            x: 0,
            y: 0,
            w: geometry.width as i16,
            h: geometry.height as i16,
        };
        unsafe {
            self.render(
                parent.resources,
                parent.leaves,
                screen,
                parent.settings(true).font,
            )
        }
        .is_ok()
    }
}
