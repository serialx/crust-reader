//! Text Settings as a Rust list with a page below it.
//!
//! The owner lends the rendered frame and the storage of the preview until `forget`. The
//! caller holds the render lock.
use super::*;
use crate::{
    app::{
        epub::children::list::HeaderSample,
        presentation_source::Source,
        scene::list::{
            layered::{self, Again, Installed, Style, Window},
            leaves::{self, Header, Leaf},
            memo::Memo,
            record, Use,
        },
        startup::replay::xp_native_simple_current,
    },
    ui_plan::{Plan, Recorder},
};
use text_settings::preview::Preview;
use xp_ui::scene::{Command, Rect, Refresh, Scene};

type Raw = *mut c_void;

/// It takes the place of the scratch hits after their publication.
#[repr(C)]
pub(super) struct Saved {
    source: Source,
    memo: Memo,
    font: i32,
}
crate::app::scene::shown_list::starts_with_source!(Saved: source);
const _: () = assert!(
    size_of::<Saved>() <= size_of::<Hits>()
        && align_of::<Saved>() <= align_of::<crust_platform::display_storage::Published<Hits>>()
);

/// The operands of one recording.
struct Labels<'a> {
    owner: &'a Owner,
    preview: Option<Preview>,
    sample: Cell<Option<HeaderSample>>,
}

impl<'a> Labels<'a> {
    /// Lay the preview out. None if there is no memory for its page.
    #[inline(never)]
    unsafe fn new(
        owner: &'a Owner,
        font: i32,
        commands: &[Command],
        sample: Option<HeaderSample>,
    ) -> Option<Self> {
        let layout = &(*owner.frame.get()).layout;
        let preview = match commands.iter().find(|c| c.resource == PREVIEW) {
            Some(command) => {
                let preview = Preview::layout(
                    owner.native.get().cast(),
                    font,
                    command.rect,
                    layout.preview_padding,
                    layout.theme.spacing,
                );
                if preview.is_none() {
                    log(b"Cannot build text preview page");
                }
                Some(preview?)
            }
            None => None,
        };
        Some(Self {
            owner,
            preview,
            sample: Cell::new(sample),
        })
    }

    fn recorder(&self) -> Recorder {
        Recorder {
            context: ptr::from_ref(self).cast_mut().cast(),
            valid: Some(xp_text_settings_valid),
            resource: Some(xp_text_settings_leaf),
            preview: ptr::null_mut(),
        }
    }

    #[inline(never)]
    unsafe fn leaf(&self, handle: u32) -> Option<Leaf> {
        let text = |id| app().resources.translate(id);
        match handle {
            HEADER => Some(Leaf::Header(Header {
                theme_rect: true,
                ..Header::titled(text(ids::STR_TEXT_SETTINGS).data)
            })),
            FOOTER => Some(Leaf::Footer {
                labels: [
                    text(ids::STR_BACK),
                    self.owner.text(handle)?,
                    text(ids::STR_DIR_UP),
                    text(ids::STR_DIR_DOWN),
                ],
                mapped: false,
            }),
            _ => self.owner.text(handle).map(Leaf::Text),
        }
    }
}

fn log(message: &[u8]) {
    unsafe {
        app().epub.log_line(
            0,
            abi::Text::from_bytes(b"TXT"),
            abi::Text::from_bytes(message),
        )
    };
}

fn painted(commands: &[Command]) -> Scene<'_> {
    Scene {
        commands,
        text: &[],
        interactions: &[],
        generation: 1,
        refresh: Refresh::None,
    }
}

#[no_mangle]
unsafe extern "C" fn xp_text_settings_valid(raw: Raw, handle: u32, generation: u32) -> bool {
    let owner = ptr::from_ref((*raw.cast::<Labels>()).owner);
    valid(owner.cast_mut().cast(), handle, generation) != 0
}

#[no_mangle]
unsafe extern "C" fn xp_text_settings_leaf(
    raw: Raw,
    plan: *mut Plan,
    command: &Command,
    clip: Rect,
    _: *const u8,
    _: usize,
) -> bool {
    let labels = &*raw.cast::<Labels>();
    if command.resource == PREVIEW {
        return labels.preview.as_ref().is_some_and(|preview| {
            preview.record(plan, clip, |at| {
                let bytes = &(*labels.owner.frame.get()).caption;
                let text = abi::Text::from_bytes(CStr::from_ptr(bytes.as_ptr().cast()).to_bytes());
                leaves::line(plan, command, clip, at, text)
            })
        });
    }
    let Some(leaf) = labels.leaf(command.resource) else {
        return false;
    };
    let mut sample = labels.sample.get();
    let drawn = leaves::draw(plan, command, clip, &leaf, &mut sample);
    labels.sample.set(sample);
    drawn
}

/// Show the built view. The hits are published and the panel is refreshed when this returns.
#[inline(always)]
pub(super) unsafe fn show(owner: &Owner, font: i32, view: &SceneView) -> bool {
    let Some((installed, sample)) = prepare(owner, font, view) else {
        return false;
    };
    let raw = ptr::from_ref(owner).cast_mut();
    publish_hits(raw.cast());
    // The model has read the scratch hits.
    let saved = owner.scratch.get().cast::<Saved>();
    saved.write(Saved {
        source: Source {
            owner: raw.cast(),
            replay: xp_text_settings_replay,
        },
        memo: Memo {
            sample,
            ..Memo::default()
        },
        font,
    });
    let memo = ptr::addr_of_mut!((*saved).memo);
    Memo::finish(memo, installed, saved.cast_const().cast(), "TextSettings");
    true
}

#[inline(never)]
unsafe fn prepare(
    owner: &Owner,
    font: i32,
    view: &SceneView,
) -> Option<(Installed, Option<HeaderSample>)> {
    let commands = core::slice::from_raw_parts(view.commands, view.command_count.into());
    let labels = Labels::new(owner, font, commands, None)?;
    let installed = layered::prepare(
        app(),
        &painted(commands),
        &labels.recorder(),
        Style::PLAIN,
        Window::None,
        ptr::null_mut(),
    )
    .ok()?;
    Some((installed, labels.sample.get()))
}

// The render lock pins this owner. A popup can change the receipt during
// the visit. Detached rows own their pixels even for a repeat request.
#[no_mangle]
unsafe extern "C" fn xp_text_settings_replay(
    raw: Raw,
    visit: Use,
    context: Raw,
    rows: Raw,
    _repeat: bool,
) -> bool {
    if raw.is_null() || visit.is_some() != rows.is_null() {
        return false;
    }
    let owner = &*raw.cast::<Owner>();
    let saved = owner.scratch.get().cast::<Saved>();
    if !xp_native_simple_current(saved.cast()) {
        return false;
    }
    let count = usize::from((*saved).memo.receipt.commands);
    let commands = (*owner.frame.get()).commands.as_slice();
    match commands.get(..count) {
        Some(commands) if count != 0 => {
            let Some(again) = again(owner, &*saved, commands) else {
                return false;
            };
            let memo = ptr::addr_of_mut!((*saved).memo);
            again
                .lend((*memo).published(saved.cast()), visit, context, rows)
                .is_ok()
        }
        _ => false,
    }
}

#[inline(never)]
unsafe fn again(owner: &Owner, saved: &Saved, commands: &[Command]) -> Option<Again> {
    // The preview measures its text before the list is recorded.
    let _files = record::files();
    let labels = Labels::new(owner, saved.font, commands, saved.memo.sample)?;
    layered::reproduce(
        app(),
        &painted(commands),
        &labels.recorder(),
        Style::PLAIN,
        &saved.memo.receipt,
        saved.memo.signature,
    )
    .ok()
}
