#![allow(unsafe_code)]
// SAFETY(unsafe_code): The render lock guards the frame, direction and overflow callbacks,
// and replay operands. Withdraw the displayed source before reuse and on drop.
use super::{
    owned::{Fixed, Percent, PercentFrame, PercentLabels},
    physical::{Fonts, Physical},
};
use crate::app::{
    abi,
    resources::Label,
    scene::painter::{Canvas, PaintTarget, Painter},
};
use core::{ffi::c_void, fmt::Write};
use xp_core::i18n::ids::*;
use xp_ui::{
    ffi::SceneView,
    reader::percent::Controls,
    scene::{Command, Error, Rect, Refresh, TruncatingArena},
    utility::{self, Texts},
};

impl<const N: usize> Fixed<N> {
    pub(super) fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }
    fn append(&mut self, bytes: &[u8]) {
        let count = bytes.len().min(N - 1 - self.len);
        self.bytes[self.len..self.len + count].copy_from_slice(&bytes[..count]);
        self.len += count;
        self.bytes[self.len] = 0;
    }
    pub(super) fn label(&self) -> Label<'_> {
        Label::new(&self.bytes[..=self.len])
    }
    pub(super) fn wire(&self) -> abi::Text {
        self.label().wire()
    }
}
impl<const N: usize> core::fmt::Write for Fixed<N> {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        self.append(text.as_bytes());
        Ok(())
    }
}

// Same bounded snprintf storage as the dialog, reused in the owner allocation.
impl PercentLabels {
    fn update(&mut self, services: &abi::Resources, value: i32) {
        self.readout.len = 0;
        self.front.len = 0;
        self.side.len = 0;
        self.keypad.len = 0;
        let format = services.label(STR_HOLD_FOR_PERCENT_KEYPAD).bytes();
        if let Some(index) = format.windows(2).position(|s| s == b"%s") {
            self.keypad.append(&format[..index]);
            self.keypad.append(services.label(STR_SELECT).bytes());
            self.keypad.append(&format[index + 2..]);
        } else {
            self.keypad.append(format);
        }
        let _ = write!(self.readout, "{value}%");
        for (buffer, key, suffix) in [
            (&mut self.front, STR_STEP_HINT_FRONT, &b" 1%"[..]),
            (&mut self.side, STR_STEP_HINT_SIDE, &b" 10%"[..]),
        ] {
            buffer.append(services.label(key).bytes());
            buffer.append(suffix);
        }
    }
}
pub(super) struct Labels<'a> {
    leaves: Option<&'static crate::app::epub::abi::XpEpubLeaves>,
    services: &'a abi::Resources,
    storage: &'a PercentLabels,
}
impl Labels<'_> {
    pub(super) fn new<'b>(
        leaves: &'static crate::app::epub::abi::XpEpubLeaves,
        services: &'static abi::Resources,
        storage: &'b PercentLabels,
    ) -> Labels<'b> {
        Labels {
            leaves: Some(leaves),
            services,
            storage,
        }
    }

    pub(super) fn text(&self, handle: u32) -> Option<abi::Text> {
        self.label(handle).map(Label::wire)
    }

    fn label(&self, handle: u32) -> Option<Label<'_>> {
        Some(match handle {
            utility::TITLE => self.services.label(STR_GO_TO_PERCENT),
            utility::CONFIRM => self.services.label(STR_CONFIRM),
            utility::READOUT => self.storage.readout.label(),
            utility::MINIMUM => Label::new(b"0%\0"),
            utility::MAXIMUM => Label::new(b"100%\0"),
            utility::KEYPAD_HINT => self.storage.keypad.label(),
            utility::KEY_OK => self.services.label(STR_OK_BUTTON),
            h if (utility::KEY_ZERO..utility::KEY_ZERO + 10).contains(&h) => {
                let digits = [
                    b"0\0", b"1\0", b"2\0", b"3\0", b"4\0", b"5\0", b"6\0", b"7\0", b"8\0", b"9\0",
                ];
                Label::new(digits[(h - utility::KEY_ZERO) as usize])
            }
            utility::HINT1 => self.storage.front.label(),
            utility::HINT2 => self.storage.side.label(),
            utility::MINUS => Label::new(b"-\0"),
            utility::PLUS => Label::new(b"+\0"),
            _ => return None,
        })
    }
}

impl Painter for Labels<'_> {
    fn valid(&self, handle: u32, generation: u32) -> bool {
        generation == 1
            && (matches!(
                handle,
                utility::FOOTER | utility::KEY_FOOTER | utility::KEY_DELETE
            ) || self.label(handle).is_some())
    }
    #[inline(always)]
    fn paint(&mut self, _: PaintTarget<'_>, command: &Command, clip: Rect) {
        let services = self.services;
        match command.resource {
            utility::KEY_DELETE => {
                if let Some(leaves) = self.leaves {
                    Physical::delete_key(leaves, command, clip);
                }
            }
            utility::KEY_FOOTER => {
                if let Some(leaves) = self.leaves {
                    let labels = keypad_labels(services);
                    // SAFETY: All six spans borrow static terminated labels.
                    unsafe {
                        leaves
                            .child_selection_physical
                            .draw_directions(services, &labels)
                    };
                }
            }
            utility::FOOTER => {
                // Native Percent paints hints after its popup without a rotated clip.
                let labels = [
                    services.translation(STR_BACK),
                    services.translation(STR_SELECT),
                    abi::TerminatedText::from_cstr(c"-"),
                    abi::TerminatedText::from_cstr(c"+"),
                ];
                Canvas(services).footer(&labels);
            }
            id => {
                if let Some(text) = self.label(id) {
                    Canvas(services).text(command, clip, text);
                }
            }
        }
    }
}
impl Texts for Labels<'_> {
    fn present(&self, handle: u32) -> Result<bool, Error> {
        self.text(handle)
            .map(|text| text.len != 0)
            .ok_or(Error::Invalid)
    }
    fn height(
        &self,
        handle: u32,
        font: i32,
        width: i16,
        style: u8,
        lines: u8,
    ) -> Result<i16, Error> {
        let text = self.label(handle).ok_or(Error::Invalid)?;
        let height = Canvas(self.services).height(text, font, width, style, lines);
        (height >= 0).then_some(height).ok_or(Error::Invalid)
    }
}

impl Percent {
    /// The caller holds the render lifetime lock; callbacks borrow only for this call.
    pub(super) unsafe fn render(
        &self,
        services: &abi::Resources,
        log: unsafe extern "C" fn(u8, abi::Text, abi::Text),
        sample: impl FnOnce(&mut utility::Layout),
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "simple-band-compare")
        ))]
        reader: (&super::super::EpubSession, &super::physical::Physical),
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "reader-strips"),
            not(feature = "app-test"),
            not(feature = "simple-band-compare")
        ))]
        page: Option<&super::super::EpubSession>,
    ) -> Result<u16, Error> {
        let frame = unsafe { &mut *self.frame.get() };
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "simple-band-compare")
        ))]
        Self::forget_source(
            #[cfg(target_pointer_width = "64")]
            &frame.shown,
            #[cfg(not(target_pointer_width = "64"))]
            &frame.layout,
        );
        frame.layout = utility::Layout::default();
        sample(&mut frame.layout);
        let result = unsafe {
            self.paint(
                frame,
                services,
                log,
                #[cfg(all(
                    feature = "display-uc8253",
                    crust_shipping,
                    not(feature = "simple-band-compare")
                ))]
                reader,
                #[cfg(all(
                    feature = "display-uc8253",
                    crust_shipping,
                    not(feature = "reader-strips"),
                    not(feature = "app-test"),
                    not(feature = "simple-band-compare")
                ))]
                page,
            )
        };
        if result.is_err() {
            self.model.with(|model| model.controls = None);
        }
        result
    }

    #[inline(never)]
    unsafe fn paint(
        &self,
        frame: &mut PercentFrame,
        services: &abi::Resources,
        log: unsafe extern "C" fn(u8, abi::Text, abi::Text),
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "simple-band-compare")
        ))]
        reader: (&super::super::EpubSession, &super::physical::Physical),
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "reader-strips"),
            not(feature = "app-test"),
            not(feature = "simple-band-compare")
        ))]
        page: Option<&super::super::EpubSession>,
    ) -> Result<u16, Error> {
        let (count, refresh) = self.build_scene(frame, services, log)?;
        let mut labels = Labels {
            leaves: self.leaves,
            services,
            storage: &frame.labels,
        };
        let view = SceneView {
            commands: frame.commands.as_ptr(),
            text: core::ptr::null(),
            interactions: core::ptr::null(),
            generation: 1,
            command_count: count,
            text_len: 0,
            interaction_count: 0,
            refresh: Refresh::None as u8,
            reserved: 0,
        };
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "simple-band-compare")
        ))]
        {
            use super::displayed;
            #[cfg(target_pointer_width = "64")]
            let slot = displayed::slot(&raw mut frame.shown);
            #[cfg(not(target_pointer_width = "64"))]
            let slot = displayed::slot(&raw mut frame.layout);
            if unsafe {
                super::menu_underlay::present(
                    reader.0,
                    reader.1,
                    self,
                    &labels,
                    &view,
                    super::menu_underlay::Request::Show(slot),
                    || {
                        self.publish(frame.controls);
                        Canvas(services).refresh(refresh);
                    },
                )
            } {
                return Ok(count);
            }
        }
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "reader-strips"),
            not(feature = "app-test"),
            not(feature = "simple-band-compare")
        ))]
        let scene = xp_ui::scene::Scene {
            commands: &frame.commands[..count.into()],
            text: &[],
            interactions: &[],
            refresh,
            generation: 1,
        };
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "reader-strips"),
            not(feature = "app-test"),
            not(feature = "simple-band-compare")
        ))]
        let bands = page.and_then(|page| {
            use crate::app::startup::replay::dialog;
            #[cfg(target_pointer_width = "64")]
            let slot = {
                fn checked<T>(storage: *mut T) -> *mut c_void {
                    crate::require_slot::<dialog::Shown, T>("epub.children.percent");
                    assert!(!storage.is_null() && storage.cast::<dialog::Shown>().is_aligned());
                    storage.cast()
                }
                checked(&raw mut frame.shown)
            };
            #[cfg(not(target_pointer_width = "64"))]
            let slot = (&raw mut frame.layout).cast();
            let facts = dialog::Operands {
                kind: dialog::Owner::Percent,
                owner: core::ptr::from_ref(self).cast_mut().cast(),
                parent: core::ptr::from_ref(page).cast_mut().cast(),
            };
            unsafe { dialog::show(slot, &scene, facts) }
        });
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "reader-strips"),
            not(feature = "app-test"),
            not(feature = "simple-band-compare")
        ))]
        let buffered = bands.is_none();
        #[cfg(not(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "reader-strips"),
            not(feature = "app-test"),
            not(feature = "simple-band-compare")
        )))]
        let buffered = true;
        if buffered && !Canvas(services).submit(&mut labels, &frame.commands[..count.into()]) {
            return Err(Error::Invalid);
        }
        self.publish(frame.controls);
        Canvas(services).refresh(refresh);
        Ok(count)
    }

    #[inline(never)]
    fn build_scene(
        &self,
        frame: &mut PercentFrame,
        services: &abi::Resources,
        log: unsafe extern "C" fn(u8, abi::Text, abi::Text),
    ) -> Result<(u16, Refresh), Error> {
        let snapshot = self.begin_render(frame.layout.touch != 0);
        frame.labels.update(services, snapshot.value());
        let labels = Labels {
            leaves: self.leaves,
            services,
            storage: &frame.labels,
        };
        let mut state = snapshot.view_state(&frame.controls);
        // Normally contact order is unchanged. Rebuild only if the new generation
        // maps the SDK's active index to a different action/value.
        for _ in 0..2 {
            frame.controls = Controls::default();
            let mut arena =
                TruncatingArena::with_hit_sink(&mut frame.commands, &mut frame.controls)?;
            let (_, refresh) = utility::interval_view(
                &mut arena,
                &state,
                &frame.layout,
                &mut Fonts(services),
                &labels,
                snapshot.keypad(),
            )?;
            let scene = arena.finish_reporting_overflow(refresh, 1, |count| unsafe {
                report_overflow(log, count)
            })?;
            let count = scene.commands.len() as u16;
            let next = snapshot.view_state(&frame.controls);
            if (state.active_action, state.active_value) != (next.active_action, next.active_value)
            {
                state = next;
                continue;
            }
            return Ok((count, refresh));
        }
        Err(Error::Invalid)
    }
}

#[inline(never)]
unsafe fn report_overflow(log: unsafe extern "C" fn(u8, abi::Text, abi::Text), count: u16) {
    let mut message = Fixed::<64>::new();
    let _ = write!(message, "Percent scene dropped {count} drawing commands");
    unsafe { log(1, abi::Text::from_terminated(b"RUI\0"), message.wire()) };
}

#[cfg(all(
    feature = "display-uc8253",
    crust_shipping,
    not(any(feature = "app-test", feature = "simple-band-compare"))
))]
mod recorded {
    use super::*;
    use crate::app::{
        epub::{render::xp_epub_page_actions, EpubSession},
        icons,
        scene::list::leaves::{Custom, Leaf},
    };
    use core::ptr;

    /// The leaf of a percent dialog above the page of an open reader. The owner lends its
    /// built labels under the render lock.
    pub(in crate::app) unsafe fn percent_leaf(
        owner: *const c_void,
        page: *const c_void,
        handle: u32,
    ) -> Option<Leaf> {
        let owner = &*owner.cast::<Percent>();
        let services = (*page.cast::<EpubSession>()).resources;
        Some(match handle {
            utility::KEY_DELETE => Leaf::Icon {
                bits: icons::key_delete(),
                size: 28,
                scene_clip: false,
            },
            utility::KEY_FOOTER => Leaf::Custom(Custom {
                draw: super::super::displayed::xp_keypad_footer_leaf,
                text: abi::Text::from_bytes(&[]),
                words: [0; 2],
            }),
            utility::FOOTER => Leaf::Footer {
                labels: [
                    services.label(STR_BACK).wire(),
                    services.label(STR_SELECT).wire(),
                    abi::Text::from_terminated(b"-\0"),
                    abi::Text::from_terminated(b"+\0"),
                ],
                mapped: false,
            },
            _ => {
                let labels = Labels {
                    leaves: owner.leaves,
                    services,
                    storage: &(*owner.frame.get()).labels,
                };
                Leaf::Text(labels.text(handle)?)
            }
        })
    }

    /// Copy the page of the open reader into the DetachedRows `out`.
    pub(in crate::app) unsafe fn percent_page(
        reader: *mut c_void,
        out: *mut c_void,
        repeat: bool,
    ) -> bool {
        xp_epub_page_actions(&*reader.cast(), None)
            .is_some_and(|root| root(reader, None, ptr::null_mut(), out, repeat))
    }
}
#[cfg(all(
    feature = "display-uc8253",
    crust_shipping,
    not(any(feature = "app-test", feature = "simple-band-compare"))
))]
pub(in crate::app) use recorded::{percent_leaf, percent_page};

fn keypad_labels(services: &abi::Resources) -> [abi::Text; 6] {
    [
        services.label(STR_BACK).wire(),
        services.label(STR_SELECT).wire(),
        abi::Text::from_terminated(b"<\0"),
        abi::Text::from_terminated(b">\0"),
        abi::Text::from_terminated(b"^\0"),
        abi::Text::from_terminated(b"v\0"),
    ]
}

#[cfg(all(
    feature = "display-uc8253",
    crust_shipping,
    not(feature = "simple-band-compare")
))]
impl Percent {
    #[cfg(not(target_pointer_width = "64"))]
    fn forget_source(layout: &utility::Layout) {
        use crate::app::{scene::shown_list, startup::replay::dialog::Shown};
        shown_list::withdraw(core::ptr::from_ref(layout).cast::<Shown>());
    }

    #[cfg(target_pointer_width = "64")]
    fn forget_source(shown: &core::mem::MaybeUninit<super::displayed::Record>) {
        crate::app::scene::shown_list::withdraw(core::ptr::from_ref(shown));
    }
}
#[cfg(all(
    feature = "display-uc8253",
    crust_shipping,
    not(feature = "simple-band-compare")
))]
impl Drop for Percent {
    fn drop(&mut self) {
        Self::forget_source(
            #[cfg(target_pointer_width = "64")]
            &self.frame.get_mut().shown,
            #[cfg(not(target_pointer_width = "64"))]
            &self.frame.get_mut().layout,
        );
    }
}
