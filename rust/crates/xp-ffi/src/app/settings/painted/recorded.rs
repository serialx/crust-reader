//! Settings describes a picture. The list owner handles the command tail and publication.
#![forbid(unsafe_code)]
use super::PaintedList;
use crate::app::{
    abi,
    scene::list::{
        layered::{Style, Underlay},
        leaves::{Custom, Header, Leaf},
        publication::{xp_recorded_list_preview, Labels},
    },
    status_preview::Preview,
};
use core::ptr;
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

impl Labels<'_> {
    pub(in crate::app) fn style(&self) -> Style {
        let underlay = if !self.live && self.digits() {
            Underlay::StatusDigits
        } else if self.list().section != 0 {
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
    pub(in crate::app) fn leaf(&self, command: &Command) -> Option<Leaf> {
        let list = self.list();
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
                    labels: self
                        .footer()
                        .map(|label| abi::Text::from_bytes(label.to_bytes())),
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
                let label = self.caption((id - CAPTIONS) as usize)?;
                return (!label.is_null()).then_some(Leaf::Caption {
                    label: label.cast(),
                    trailing: ptr::null(),
                    help: id != CAPTIONS,
                });
            }
            _ => {}
        }

        let frozen = self.rows()?;
        if let Some(icon) = frozen.icon(command.resource) {
            return (command.kind == Kind::Bitmap as u8).then(|| Leaf::Icon {
                bits: frozen.icon_bits(icon),
                size: 32,
                scene_clip: false,
            });
        }
        let text = frozen.text(command.resource).ok()?;
        Some(Leaf::Text(abi::Text::from_bytes(text.to_bytes())))
    }
}
