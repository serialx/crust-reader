//! Settings describes a picture. The list owner handles the command tail and publication.
use super::PaintedList;
use crate::app::{
    abi,
    epub::children::list::HeaderSample,
    icons,
    scene::{
        list::{
            layered::{Style, Underlay},
            leaves::{Custom, Header, Leaf},
            publication::xp_recorded_list_preview,
        },
        list_host::bank::Sealed,
    },
    status_preview::Preview,
};
use core::{cell::Cell, ffi::CStr, ptr, slice};
use xp_ui::{
    scene::{Command, Kind},
    settings::view::{FOOTER, HEADER, PREVIEW},
};

pub(in crate::app) use crate::app::scene::list::publication::{
    capture, parent, prepare, storage, Recorded, Upload,
};

const CAPTIONS: u32 = 0x8000_0004;

impl PaintedList {
    pub(in crate::app) fn remapped(&self) -> bool {
        !self.remap_captions.is_null()
    }
}

/// The operands of one recording.
pub(in crate::app) struct Labels<'a> {
    pub(in crate::app) list: &'a PaintedList,
    /// The preview reads new samples after this recording.
    pub(in crate::app) live: bool,
    pub(in crate::app) sample: Cell<Option<HeaderSample>>,
}

impl<'a> Labels<'a> {
    pub(in crate::app) fn new(
        list: &'a PaintedList,
        live: bool,
        sample: Option<HeaderSample>,
    ) -> Self {
        Self {
            list,
            live,
            sample: Cell::new(sample),
        }
    }

    pub(in crate::app) unsafe fn digits(&self) -> bool {
        self.list.preview.as_ref().is_some_and(Preview::digits)
    }

    pub(in crate::app) unsafe fn style(&self) -> Style {
        let underlay = if !self.live && self.digits() {
            Underlay::StatusDigits
        } else if self.list.section != 0 {
            Underlay::Settings
        } else {
            Underlay::Standard
        };
        Style {
            underlay,
            ..Style::PLAIN
        }
    }

    #[inline(never)]
    pub(in crate::app) unsafe fn leaf(&self, command: &Command) -> Option<Leaf> {
        let list = self.list;
        match command.resource {
            HEADER => {
                return (!list.title.is_null()).then(|| {
                    Leaf::Header(Header {
                        trailing: list.trailing.cast(),
                        ..Header::titled(list.title.cast())
                    })
                })
            }
            FOOTER => {
                return Some(Leaf::Footer {
                    labels: list
                        .footer
                        .map(|p| abi::Text::from_bytes(CStr::from_ptr(p).to_bytes())),
                    mapped: true,
                })
            }
            PREVIEW if !list.preview.is_null() => {
                return Some(Leaf::Custom(Custom {
                    draw: xp_recorded_list_preview,
                    text: abi::Text {
                        data: list.preview.cast_const().cast(),
                        len: Preview::SAMPLE_BYTES,
                    },
                    words: [0; 2],
                }))
            }
            id @ CAPTIONS..=0x8000_0007 if !list.remap_captions.is_null() => {
                let label = (*list.remap_captions).labels[(id - CAPTIONS) as usize];
                return (!label.is_null()).then_some(Leaf::Caption {
                    label: label.cast(),
                    trailing: ptr::null(),
                    help: id != CAPTIONS,
                });
            }
            _ => {}
        }

        if list.count == 0 || list.rows.is_null() {
            return None;
        }
        // SAFETY: First recording reads the producer's sealed prefix. A repeat
        // first proves its source and holds the owner under the same render
        // exclusion. The bank and all its cells last until withdrawal.
        let rows = slice::from_raw_parts(list.rows, usize::from(list.count));
        let bank = Sealed::seal(rows, (), list);
        let frozen = bank.freeze();
        if let Some(icon) = frozen.icon(command.resource) {
            return (command.kind == Kind::Bitmap as u8).then(|| Leaf::Icon {
                bits: icons::settings_bits(icon),
                size: 32,
                scene_clip: false,
            });
        }
        let text = frozen.text(command.resource).ok()?;
        Some(Leaf::Text(abi::Text::from_bytes(text.to_bytes())))
    }
}

/// The native probe exercises this same check before any pointer cast or write.
#[cfg(all(crust_shipping, target_pointer_width = "64"))]
#[no_mangle]
pub extern "C" fn crust_sim_settings_slot() {
    use crate::app::scene::list::publication::SLOTS;
    const _: () = assert!(!crate::fits::<Recorded, [Command; SLOTS]>());
    crate::require_slot::<Recorded, [Command; SLOTS]>("Settings.recorded");
}
