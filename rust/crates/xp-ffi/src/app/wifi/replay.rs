//! The Wi-Fi list as a Rust list.
//!
//! The radio may change while the completed view remains on screen. The frame keeps the
//! texts of the view (`Wifi::keep_text`), and the retired hits hold `Shown`. The caller
//! holds the render lock.
use super::{paint, wifi_owner::PresentedText, SceneView, Wifi};
use crate::{
    app::{
        abi, app,
        epub::children::list::HeaderSample,
        presentation_source::Source,
        scene::list::{
            layered::{self, Again, Installed, Style, Underlay, Window},
            layers::Refusal,
            leaves::{self, Custom, Header, Leaf},
            memo::Memo,
            sleep_copy, Use,
        },
        startup::replay::xp_native_simple_current,
        App,
    },
    ui_plan::{Plan, Recorder},
};
use core::{
    cell::Cell,
    ffi::{c_char, c_void, CStr},
    ptr, slice,
};
use xp_ui::{
    network::wifi_physical::{DrawKind, PaintData},
    scene::{Command, Rect, Refresh, Scene},
};

type Raw = *mut c_void;

/// It takes the place of the hits after the model has copied them.
#[repr(C)]
pub(super) struct Shown {
    source: Source,
    pub(super) memo: Memo,
}
crate::app::scene::shown_list::starts_with_source!(Shown: source);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(
    size_of::<Shown>() <= size_of::<xp_ui::network::wifi_view::Hits>()
        && align_of::<Shown>() <= align_of::<xp_ui::network::wifi_view::Hits>()
);

/// A view on the panel. The drop ends its update after the refresh.
pub(super) struct Native {
    owner: *const Wifi,
    installed: Option<Installed>,
    sample: Option<HeaderSample>,
    /// Without a snapshot the view is shown, but no screen can repeat it.
    recorded: bool,
}

pub(super) fn slot(wifi: &Wifi) -> *mut Shown {
    wifi.presentation_storage().cast()
}

#[inline(never)]
pub(super) unsafe fn prepare(app: &'static App, wifi: &Wifi, view: &SceneView) -> Option<Native> {
    let commands = slice::from_raw_parts(view.commands, view.command_count.into());
    let labels = Labels::new(wifi, None, None);
    let installed = layered::prepare(
        app,
        &painted(commands),
        &labels.recorder(),
        Style::PLAIN,
        Window::None,
        ptr::null_mut(),
    )
    .ok()?;
    Some(Native {
        owner: wifi,
        installed: Some(installed),
        sample: labels.sample.get(),
        recorded: wifi.keep_text(),
    })
}

impl Drop for Native {
    fn drop(&mut self) {
        let Some(installed) = self.installed.take() else {
            return;
        };
        let mut unused = Memo::default();
        unsafe {
            let shown = slot(&*self.owner);
            let (memo, source) = if self.recorded {
                shown.write(Shown {
                    source: Source {
                        owner: self.owner.cast_mut().cast(),
                        replay: xp_wifi_replay,
                    },
                    memo: Memo {
                        sample: self.sample,
                        ..Memo::default()
                    },
                });
                (ptr::addr_of_mut!((*shown).memo), shown.cast_const().cast())
            } else {
                (ptr::from_mut(&mut unused), ptr::null())
            };
            Memo::finish(memo, installed, source, "Wi-Fi");
        }
    }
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

/// The operands of one recording. `text` replaces the live texts of the radio.
struct Labels<'a> {
    wifi: &'a Wifi,
    text: Option<&'a PresentedText>,
    sample: Cell<Option<HeaderSample>>,
}
impl<'a> Labels<'a> {
    fn new(wifi: &'a Wifi, text: Option<&'a PresentedText>, sample: Option<HeaderSample>) -> Self {
        Self {
            wifi,
            text,
            sample: Cell::new(sample),
        }
    }

    fn recorder(&self) -> Recorder {
        Recorder {
            context: ptr::from_ref(self).cast_mut().cast(),
            valid: Some(xp_wifi_valid),
            resource: Some(xp_wifi_leaf),
            preview: ptr::null_mut(),
        }
    }

    #[inline(never)]
    unsafe fn leaf(&self, command: &Command) -> Option<Leaf> {
        let Some(PaintData { labels, kind }) = self.wifi.labels(command, self.text) else {
            // The first picture leaves out a text that does not fit, as the buffered painter does.
            return self.text.is_none().then_some(Leaf::Nothing);
        };
        let text = |p: *const c_char| abi::Text::from_bytes(CStr::from_ptr(p).to_bytes());
        Some(match kind {
            DrawKind::Header => Leaf::Header(Header {
                trailing: labels[1].cast(),
                ..Header::titled(labels[0].cast())
            }),
            DrawKind::Footer => Leaf::Footer {
                labels: labels.map(text),
                mapped: false,
            },
            DrawKind::Subheader | DrawKind::Help => Leaf::Caption {
                label: labels[0].cast(),
                trailing: labels[1].cast(),
                help: matches!(kind, DrawKind::Help),
            },
            _ => Leaf::Custom(Custom {
                draw: xp_wifi_leaf_text,
                text: text(labels[0]),
                words: [kind as u32, 0],
            }),
        })
    }
}

#[no_mangle]
unsafe extern "C" fn xp_wifi_valid(raw: Raw, handle: u32, generation: u32) -> bool {
    generation == 1 && (*raw.cast::<Labels>()).wifi.has_resource(handle)
}

#[no_mangle]
unsafe extern "C" fn xp_wifi_leaf(
    raw: Raw,
    plan: *mut Plan,
    command: &Command,
    clip: Rect,
    _: *const u8,
    _: usize,
) -> bool {
    let labels = &*raw.cast::<Labels>();
    let Some(leaf) = labels.leaf(command) else {
        return false;
    };
    let mut sample = labels.sample.get();
    let drawn = leaves::draw(plan, command, clip, &leaf, &mut sample);
    labels.sample.set(sample);
    drawn
}

/// The texts that Wi-Fi fits and places itself. The leaf ends with a NUL.
#[no_mangle]
unsafe extern "C" fn xp_wifi_leaf_text(
    leaf: *const c_void,
    plan: Raw,
    command: &Command,
    clip: Rect,
) -> bool {
    let (Some(app), leaf) = (app(), &*leaf.cast::<Custom>()) else {
        return false;
    };
    let kind = [
        DrawKind::Centered,
        DrawKind::FlowText,
        DrawKind::Wrapped,
        DrawKind::WrappedBottom,
    ]
    .into_iter()
    .find(|kind| *kind as u32 == leaf.words[0])
    .unwrap_or(DrawKind::Text);
    leaves::scoped(plan.cast(), Some(&clip), || {
        paint::recorded(app.resources, command, clip, leaf.text.data.cast(), kind)
    });
    true
}

/// Record the rows of `wifi` again with the texts of the shown view.
#[inline(never)]
pub(super) unsafe fn freeze(
    wifi: &Wifi,
    text: &PresentedText,
    memo: &Memo,
    commands: &[Command],
    out: Raw,
) -> Result<(), Refusal> {
    let app = app().ok_or(Refusal::Display)?;
    again(app, wifi, text, memo, commands)?.give(&memo.receipt, true, out)
}

#[no_mangle]
unsafe extern "C" fn xp_wifi_replay(
    owner: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if owner.is_null() || visit.is_some() != out.is_null() {
        return false;
    }
    let wifi = &*owner.cast::<Wifi>();
    let shown = slot(wifi);
    if !xp_native_simple_current(shown.cast()) {
        return false;
    }
    let (Some(app), Some(commands)) = (
        app(),
        wifi.presented_commands((*shown).memo.receipt.commands),
    ) else {
        return false;
    };
    let commands = slice::from_raw_parts(commands, (*shown).memo.receipt.commands.into());
    // Repeat capture defers pixels until the radio has been torn down.
    // A failed copy must return failure without attempting a live freeze.
    if repeat && !out.is_null() {
        return copy(app, wifi, &(*shown).memo, commands, out);
    }
    let Ok(again) = again(app, wifi, &wifi.kept_text(), &(*shown).memo, commands) else {
        return false;
    };
    again
        .lend((*shown).memo.published(shown.cast()), visit, context, out)
        .is_ok()
}

#[inline(never)]
unsafe fn copy(
    app: &'static App,
    wifi: &Wifi,
    memo: &Memo,
    commands: &[Command],
    out: Raw,
) -> bool {
    let text = wifi.kept_text();
    let labels = Labels::new(wifi, Some(&text), None);
    sleep_copy::described(
        app,
        commands,
        &memo.receipt,
        memo.sample,
        Underlay::Standard,
        sleep_copy::First::Later,
        out,
        &mut |command| labels.leaf(command),
    )
}

#[inline(never)]
unsafe fn again(
    app: &'static App,
    wifi: &Wifi,
    text: &PresentedText,
    memo: &Memo,
    commands: &[Command],
) -> Result<Again, Refusal> {
    let labels = Labels::new(wifi, Some(text), memo.sample);
    layered::reproduce(
        app,
        &painted(commands),
        &labels.recorder(),
        Style::PLAIN,
        &memo.receipt,
        memo.signature,
    )
}
