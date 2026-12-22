use super::{
    owned::Qr,
    physical::{Fonts, Physical},
};
use crate::app::abi;
use core::ffi::c_void;
use xp_core::{glyph::GlyphTarget, i18n::ids::STR_BACK};
use xp_ui::{
    ffi::{Paint, SceneView},
    scene::{Arena, Command, Error, Rect, Refresh},
    utility::{self, Texts},
};

struct Drawing<'a> {
    services: &'static abi::Resources,
    physical: &'a Physical,
    payload: abi::Text,
}
impl Drawing<'_> {
    // The scene lends its current target exclusively for this synchronous resource.
    // Band preparation freezes compact modules separately, before transfer.
    #[inline(never)]
    unsafe fn modules(&self, rect: Rect, target: *const GlyphTarget) {
        use crate::app::resources::Buffer;
        use xp_core::{assets, glyph::Surface};

        let Some(text) = (unsafe { self.payload.bytes() }) else {
            return;
        };
        let (payload, version, bytes) = assets::qr_bitmap_plan(text);
        let bitmap = Buffer::allocate(self.services, abi::MEMORY_DEFAULT, bytes);
        let bits = bitmap
            .as_ref()
            .map_or(core::ptr::null_mut(), Buffer::as_ptr);
        // The encoder initializes the entire packed grid on success. A failed
        // allocation or encode leaves the background and refresh unchanged.
        if !unsafe { (self.physical.qr)(abi::Text::from_bytes(payload), version, bits, bytes) } {
            return;
        }
        let (Some(bitmap), Some(target)) = (bitmap, unsafe { target.as_ref() }) else {
            return;
        };
        if target.buffer.is_null() || !target.valid() {
            return;
        }
        let modules = unsafe { core::slice::from_raw_parts(bitmap.as_ptr(), bytes) };
        let buffer =
            unsafe { core::slice::from_raw_parts_mut(target.buffer, target.buffer_len as usize) };
        let mut surface = unsafe { Surface::from_validated(target, buffer) };
        assets::paint_qr(
            &mut surface,
            modules,
            version * 4 + 17,
            [rect.x.into(), rect.y.into(), rect.w.into(), rect.h.into()],
        );
    }

    unsafe extern "C" fn valid(_: *mut c_void, handle: u32, generation: u32) -> u8 {
        u8::from(
            generation == 1 && matches!(handle, utility::HEADER | utility::FOOTER | utility::QR),
        )
    }
    unsafe extern "C" fn paint(
        context: *mut c_void,
        target: *const GlyphTarget,
        command: *const Command,
        clip: Rect,
    ) {
        let this = unsafe { &*context.cast::<Self>() };
        let command = unsafe { &*command };
        match command.resource {
            utility::HEADER => {
                #[cfg(any(feature = "app-test", not(feature = "band-only")))]
                let title = unsafe { this.services.translate(xp_core::i18n::ids::STR_DISPLAY_QR) };
                #[cfg(not(any(feature = "app-test", feature = "band-only")))]
                unsafe {
                    crate::app::header::reader(command.rect, title, false)
                };
                #[cfg(feature = "app-test")]
                unsafe {
                    (this.physical.header)(command.rect, title, 0)
                }
            }
            utility::FOOTER => {
                let empty = abi::Text::from_terminated(b"\0");
                let labels = [
                    unsafe { this.services.translate(STR_BACK) },
                    empty,
                    empty,
                    empty,
                ];
                #[cfg(feature = "app-test")]
                unsafe {
                    (this.physical.utility_footer)(clip, labels.as_ptr())
                };
                #[cfg(not(feature = "app-test"))]
                unsafe {
                    crate::app::hints::paint(this.services, &labels, Some(clip))
                };
            }
            utility::QR => unsafe { this.modules(command.rect, target) },
            _ => {}
        }
    }
}
// QR has physical resources only; requesting text metrics would be a contract error.
impl Texts for Drawing<'_> {
    fn present(&self, _: u32) -> Result<bool, Error> {
        Err(Error::Invalid)
    }
    fn height(&self, _: u32, _: i32, _: i16, _: u8, _: u8) -> Result<i16, Error> {
        Err(Error::Invalid)
    }
}
impl Qr {
    pub(super) fn input(&self, input: xp_ui::model::Input) -> super::input::Update {
        use xp_ui::model::{Effect, EffectKind, BACK};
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
                    model
                        .state
                        .update(&input, None, &Default::default())
                        .navigation
                },
                retry: admission.retry,
                haptic: false,
                long_haptic: false,
            }
        })
    }

    /// Caller holds the render lifetime lock and parent's resource guard.
    pub(super) unsafe fn render(
        &self,
        services: &'static abi::Resources,
        physical: &Physical,
        sample: impl FnOnce(&mut utility::Layout),
    ) -> Result<u16, Error> {
        let frame = unsafe { &mut *self.frame.get() };
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        Self::forget_layout(&frame.layout);
        frame.layout = utility::Layout::default();
        sample(&mut frame.layout);
        let result = unsafe { self.draw(services, physical) };
        self.model.with(|model| {
            if result.is_err() {
                model.gate.reject();
            } else {
                model.gate.publish(true);
            }
        });
        result
    }

    #[inline(never)]
    unsafe fn draw(
        &self,
        services: &'static abi::Resources,
        physical: &Physical,
    ) -> Result<u16, Error> {
        let snapshot = self.model.with(|model| model.state);
        let frame = unsafe { &mut *self.frame.get() };
        if !frame.commands.recover(services) {
            return Err(Error::Capacity);
        }
        let mut drawing = Drawing {
            services,
            physical,
            payload: self.payload.wire(),
        };
        let mut arena = Arena::new(frame.commands.as_mut_slice(), &mut [], &mut [])?;
        let (_, refresh) = utility::view(
            &mut arena,
            &snapshot,
            &frame.layout,
            &mut Fonts(services),
            &drawing,
            Default::default(),
        )?;
        let scene = arena.finish(refresh, 1)?;
        let view = SceneView {
            commands: scene.commands.as_ptr(),
            text: core::ptr::null(),
            interactions: core::ptr::null(),
            generation: 1,
            command_count: scene.commands.len() as u16,
            text_len: 0,
            interaction_count: 0,
            refresh: Refresh::None as u8,
            reserved: 0,
        };
        let paint = Paint {
            context: (&mut drawing as *mut Drawing<'_>).cast(),
            clear: None,
            text: None,
            resource_valid: Some(Drawing::valid),
            resource: Some(Drawing::paint),
        };
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        let bands = unsafe {
            Self::prepare_bands(&mut frame.layout, &scene, drawing.payload, &view, &paint)
        };
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        let buffered = bands.is_none();
        #[cfg(not(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        )))]
        let buffered = true;
        if buffered && unsafe { crate::app::scene::paint(services, &view, &paint) } == 0 {
            return Err(Error::Invalid);
        }
        self.model.with(|model| model.state.publish(&snapshot));
        unsafe { (services.refresh)(refresh as u8) };
        Ok(view.command_count)
    }
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
impl Qr {
    // End the binding's stack lifetime before a buffered encoder fallback.
    #[inline(never)]
    unsafe fn prepare_bands<'a>(
        layout: &mut utility::Layout,
        scene: &xp_ui::scene::Scene<'a>,
        payload: abi::Text,
        view: &SceneView,
        paint: &Paint,
    ) -> Option<crate::app::scene::Painted<'a>> {
        let mut binding = crate::app::startup::replay::Binding::qr(
            core::ptr::from_mut(layout).cast(),
            scene.commands.try_into().ok()?,
            payload,
        );
        crate::app::scene::try_bands_with_owner(
            scene,
            crate::app::scene::SimpleScreen::Qr,
            payload.data,
            payload.len,
            view,
            paint,
            core::ptr::from_mut(&mut binding).cast(),
        )
    }

    fn forget_layout(layout: &utility::Layout) {
        // After the commands are built, their layout storage holds the native receipt.
        const {
            assert!(core::mem::size_of::<utility::Layout>() >= core::mem::size_of::<Command>());
        }
        crate::app::scene::forget_command_source((core::ptr::from_ref(layout).cast(), 1));
    }
}
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
impl Drop for Qr {
    fn drop(&mut self) {
        Self::forget_layout(&self.frame.get_mut().layout);
    }
}
