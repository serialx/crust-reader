#![allow(unsafe_code)]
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
        #[allow(unused_mut)]
        let mut bitmap = Buffer::allocate(self.services, abi::MEMORY_DEFAULT, bytes);
        #[cfg(feature = "app-test")]
        {
            let Some(encode) = self.physical.qr else {
                return;
            };
            let bits = bitmap
                .as_ref()
                .map_or(core::ptr::null_mut(), Buffer::as_ptr);
            // SAFETY: the fixture borrows the payload and initializes the entire packed grid on success.
            if !unsafe { encode(abi::Text::from_bytes(payload), version, bits, bytes) } {
                return;
            }
        }
        #[cfg(not(feature = "app-test"))]
        if !crate::app::qr::fill(self.services, payload, version, bitmap.as_mut(), bytes) {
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
        if unsafe { self.show_recorded(services, &mut frame.layout, &view, refresh, &snapshot) } {
            return Ok(view.command_count);
        }
        if unsafe { crate::app::scene::paint(services, &view, &paint) } == 0 {
            return Err(Error::Invalid);
        }
        self.publish(services, refresh, &snapshot);
        Ok(view.command_count)
    }

    fn publish(&self, services: &abi::Resources, refresh: Refresh, snapshot: &utility::State) {
        self.model.with(|model| model.state.publish(snapshot));
        unsafe { (services.refresh)(refresh as u8) };
    }

    /// Record the picture and lend it to the panel until the refresh returns. The caller
    /// paints a complete frame buffer when this refuses. The loan stays out of its frame.
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    #[inline(never)]
    unsafe fn show_recorded(
        &self,
        services: &abi::Resources,
        layout: &mut utility::Layout,
        view: &SceneView,
        refresh: Refresh,
        snapshot: &utility::State,
    ) -> bool {
        let commands = core::slice::from_raw_parts(view.commands, view.command_count.into());
        let scene = crate::app::scene::shown_list::scene(commands);
        let Some(_update) = replay::show(layout, &scene, self.payload.wire()) else {
            return false;
        };
        self.publish(services, refresh, snapshot);
        true
    }
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
impl Qr {
    fn forget_layout(layout: &utility::Layout) {
        // After the commands are built, their layout storage holds the picture record.
        let record = core::ptr::from_ref(layout).cast::<replay::Shown>();
        crate::app::scene::shown_list::withdraw(record);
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

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
mod replay {
    use super::*;
    use crate::app::{
        qr_plan,
        scene::{
            list::{
                layered::Window,
                leaves::{Custom, Header, Leaf},
                Use,
            },
            shown_list::{self, Loan, Publish, Slot},
        },
        startup::replay::{dialog::Hints, xp_native_simple_current},
        App,
    };
    use core::ptr;
    use xp_core::i18n::ids::STR_DISPLAY_QR;
    use xp_ui::scene::{Kind, Scene};

    type Raw = *mut c_void;

    /// The activity lends all four commands and the payload until it forgets the layout.
    #[repr(C)]
    pub(super) struct Shown {
        slot: Slot,
        commands: *const [Command; 4],
        payload: abi::Text,
    }
    shown_list::starts_with_source!(Shown: slot);
    const _: () = {
        assert!(size_of::<Shown>() <= size_of::<utility::Layout>());
        assert!(align_of::<Shown>() <= align_of::<utility::Layout>());
    };

    static SCREEN: shown_list::Screen = shown_list::Screen {
        name: "QR",
        replay: xp_qr_replay,
        window: Window::None,
        publish: Publish::Complete,
    };

    unsafe fn leaf(app: &App, payload: abi::Text, handle: u32) -> Option<Leaf> {
        Some(match handle {
            utility::HEADER => {
                Leaf::Header(Header::titled(app.resources.translate(STR_DISPLAY_QR).data))
            }
            utility::FOOTER => Hints::Back.leaf(),
            utility::QR => Leaf::Custom(Custom {
                draw: xp_qr_leaf,
                text: payload,
                words: [0; 2],
            }),
            _ => return None,
        })
    }

    #[no_mangle]
    unsafe extern "C" fn xp_qr_leaf(
        leaf: *const c_void,
        plan: Raw,
        command: &Command,
        clip: Rect,
    ) -> bool {
        let text = (*leaf.cast::<Custom>()).text;
        let (Some(app), Some(text)) = (crate::app::app(), text.bytes()) else {
            return false;
        };
        qr_plan::record(app.resources, plan, command.rect, clip, text)
    }

    #[inline(never)]
    pub(super) unsafe fn show<'a>(
        layout: *mut utility::Layout,
        scene: &'a Scene<'_>,
        payload: abi::Text,
    ) -> Option<Loan<'a>> {
        let app = crate::app::app()?;
        let commands: &[Command; 4] = scene.commands.try_into().ok()?;
        let shown = layout.cast::<Shown>();
        ptr::addr_of_mut!((*shown).commands).write(commands);
        ptr::addr_of_mut!((*shown).payload).write(payload);
        let describe = |handle| leaf(app, payload, handle);
        shown_list::show(app, scene, &describe, None, layout.cast(), &SCREEN)
    }

    // Both live and detached reads require the displayed record. The copy owns the exact
    // payload bytes before a visitor reads it.
    #[no_mangle]
    unsafe extern "C" fn xp_qr_replay(
        slot: Raw,
        visit: Use,
        context: Raw,
        out: Raw,
        _repeat: bool,
    ) -> bool {
        use utility::{FOOTER, HEADER, QR};
        if slot.is_null() || visit.is_some() != out.is_null() || !xp_native_simple_current(slot) {
            return false;
        }
        let shown = slot.cast::<Shown>();
        let commands = &*(*shown).commands;
        let payload = (*shown).payload;
        if commands[0].kind != Kind::Clear as u8
            || commands[1..]
                .iter()
                .zip([HEADER, QR, FOOTER])
                .any(|(c, id)| {
                    c.kind != Kind::Bitmap as u8 || c.resource != id || c.generation != 1
                })
        {
            return false;
        }
        let Some(app) = crate::app::app() else {
            return false;
        };
        let describe = |handle| leaf(app, payload, handle);
        let below = ptr::null_mut();
        shown_list::copy_above(
            app,
            commands,
            &describe,
            below,
            slot.cast(),
            visit,
            context,
            out,
        )
    }
}
