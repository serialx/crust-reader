//! The hit bank released by publish() holds the displayed receipt. The next
//! draw forgets it before it writes hits into that bank. Every call here runs
//! under the render lock, which also pins the frame and the chapter names.
use super::{cuts::Cuts, *};
use crate::{
    app::{
        epub::book_owner::log,
        row_presenter::chapter_cuts::Cuts as Lengths,
        scene::{
            self,
            list::{
                layered::{self, Published, Style, Underlay, Window},
                layers::Receipt,
                leaves::{self, Leaf},
                record,
                sleep_copy::{self, First},
                target, xp_native_source_publish, Use,
            },
        },
        startup::replay::xp_native_simple_current,
    },
    font_registry::Owner as Fonts,
    ui_plan::{Plan, Recorder},
};
use core::{ffi::CStr, mem::align_of};
use xp_ui::{
    network::wifi_resources::SmallZ,
    scene::{Kind, Rect, MAX_TEXT_BYTES},
};

type Raw = *mut c_void;

/// PresentationSource. The renderer keeps the address of this head.
#[repr(C)]
struct Source {
    owner: Raw,
    replay: scene::list::Replay,
}
#[repr(C)]
pub(super) struct Shown {
    source: Source,
    receipt: Receipt,
    signature: u32,
    count: u16,
    frame: *const Frame,
}
type Bank = [Interaction; 32];
#[cfg(any(not(crust_shipping), target_pointer_width = "32"))]
const _: () = {
    assert!(size_of::<Shown>() <= size_of::<Bank>() && align_of::<Shown>() <= align_of::<Bank>());
};
scene::shown_list::starts_with_source!(Shown: source);
impl Frame {
    unsafe fn presented(&self) -> &[Command] {
        let shown = self.shown.get();
        let count = if shown.is_null() {
            0
        } else {
            usize::from((*shown).count)
        };
        (*self.commands.get()).get(..count).unwrap_or_default()
    }

    /// The renderer may show another source by now. Forget only our own.
    pub(super) unsafe fn forget(&self) {
        let shown = self.shown.replace(ptr::null_mut());
        if !shown.is_null() {
            scene::shown_list::withdraw(shown);
        }
    }

    /// Call before the arena is reused. A replaced picture has no usable cuts.
    #[inline(never)]
    pub(super) unsafe fn take_cuts(&self, cuts: &mut Cuts) {
        let shown = self.shown.get();
        if !shown.is_null() && xp_native_simple_current(shown.cast()) {
            cuts.read(self.presented());
        }
        self.forget();
    }

    unsafe fn text(&self, handle: u32) -> Option<&[u8]> {
        let label = (self.label)(&*self.owner, handle);
        (!label.is_null()).then(|| CStr::from_ptr(label.cast()).to_bytes())
    }
}

/// The labels of one recording, and the title lengths of a new picture.
struct Labels<'a> {
    frame: &'a Frame,
    fonts: *const Fonts,
    cuts: Option<&'a mut Lengths>,
}
impl Labels<'_> {
    fn recorder(&mut self) -> Recorder {
        Recorder {
            context: ptr::from_mut(self).cast(),
            valid: Some(valid),
            resource: Some(resource),
            preview: ptr::null_mut(),
        }
    }
    /// The lengths hold only while the font files supply the metrics.
    unsafe fn metrics(&self) -> bool {
        (*(*self.fonts).cache.get()).file_metrics()
    }
}

unsafe extern "C" fn valid(raw: Raw, handle: u32, generation: u32) -> bool {
    let labels = &*raw.cast::<Labels<'_>>();
    generation == 1
        && labels
            .frame
            .text(handle)
            .is_some_and(|text| text.len() < MAX_TEXT_BYTES)
}
unsafe extern "C" fn resource(
    raw: Raw,
    plan: *mut Plan,
    c: &Command,
    clip: Rect,
    _: *const u8,
    _: usize,
) -> bool {
    let labels = &mut *raw.cast::<Labels<'_>>();
    let Some(text) = labels.frame.text(c.resource) else {
        return false;
    };
    if c.kind == Kind::TextHandle as u8 && c.resource < xtc::TITLE {
        if labels.cuts.is_some() && !labels.metrics() {
            labels.cuts = None;
        }
        if let Some(cuts) = labels.cuts.as_deref_mut() {
            return title(cuts, labels.fonts, plan, c, clip, text);
        }
    }
    leaves::draw(
        plan,
        c,
        clip,
        &Leaf::Text(wire::Text::from_bytes(text)),
        &mut None,
    )
}

/// Draw a chapter title from its saved length, or measure it and save the length.
#[inline(never)]
unsafe fn title(
    cuts: &mut Lengths,
    fonts: *const Fonts,
    plan: *mut Plan,
    c: &Command,
    clip: Rect,
    text: &[u8],
) -> bool {
    let mut line = SmallZ::new();
    let resources = app::app().unwrap().resources;
    let fitted = cuts.fit(c, text, record::generation(fonts), &mut line, |z| {
        resources.text_width(wire::Text::from_bytes(z), c.font, c.style)
    });
    let text = match fitted {
        Ok(true) => line.as_bytes(),
        Ok(false) => text,
        // No memory for the line refuses the picture.
        Err(_) => return false,
    };
    leaves::draw(
        plan,
        c,
        clip,
        &Leaf::Text(wire::Text::from_bytes(text)),
        &mut None,
    )
}

impl Chapters {
    /// Prepare the list, publish the new hit bank, refresh, then put the
    /// receipt into the bank that input no longer reads.
    #[inline(never)]
    pub(super) unsafe fn present(
        &self,
        frame: &Frame,
        scene: &Scene<'_>,
        bank: usize,
        cuts: &mut Cuts,
    ) -> bool {
        let app = app::app().unwrap();
        let count = scene.commands.len();
        cuts.begin_at(scene.commands);
        let fonts = target().fonts;
        let mut labels = Labels {
            frame,
            fonts,
            cuts: Some(cuts.lengths()),
        };
        let installed = layered::prepare(
            app,
            scene,
            &labels.recorder(),
            Style::PLAIN,
            Window::None,
            ptr::null_mut(),
        );
        let measured = labels.cuts.is_some();
        let Ok(installed) = installed else {
            return false;
        };
        // Binding the glyphs moved the font table, but the lengths stay valid.
        let generation = record::generation(fonts);
        self.publish();
        (app.resources.refresh)(Refresh::Fast as u8);
        let done = installed.finish();
        // A picture without all its glyphs has no usable lengths.
        let valid = measured && !done.receipt.partial();
        cuts.lengths().generation = if valid { generation } else { 0 };
        #[cfg(all(crust_shipping, target_pointer_width = "64"))]
        crate::require_slot::<Shown, Bank>("xtc.chapters");
        let shown = frame.hits[bank ^ 1].get().cast::<Shown>();
        shown.write(Shown {
            source: Source {
                owner: shown.cast(),
                replay: xp_xtc_chapters_replay,
            },
            receipt: done.receipt,
            signature: done.signature,
            count: count as u16,
            frame,
        });
        frame.shown.set(shown);
        // This list is published also if the panel did not take every row.
        xp_native_source_publish(shown.cast());
        log::message(
            app.epub,
            2,
            b"FBF",
            format_args!("XtcReaderChapterSelection bands={}", done.bands),
        );
        let commands = &mut *frame.commands.get();
        cuts.save(&mut commands[..count], |id| self.named(id));
        true
    }
}

/// Record the shown list again for one synchronous visit, or for one set of frozen rows.
#[inline(never)]
unsafe fn deliver(slot: Raw, visit: Use, context: Raw, out: Raw) -> bool {
    let shown = &mut *slot.cast::<Shown>();
    let frame = &*shown.frame;
    let Some(app) = app::app() else {
        return false;
    };
    let scene = Scene {
        commands: frame.presented(),
        text: &[],
        interactions: &[],
        refresh: Refresh::None,
        generation: 1,
    };
    let mut labels = Labels {
        frame,
        fonts: ptr::null(),
        cuts: None,
    };
    let published = Published {
        receipt: &mut shown.receipt,
        source: slot,
        signature: shown.signature,
        popups: true,
    };
    layered::replay(
        app,
        &scene,
        &labels.recorder(),
        Style::PLAIN,
        published,
        visit,
        context,
        out,
    )
    .is_ok()
}

/// A repeatable copy owns its labels and commands, so it can outlive the book.
/// None means that there is no memory for the commands.
#[inline(never)]
unsafe fn copy(slot: Raw, out: Raw) -> Option<bool> {
    let shown = &*slot.cast::<Shown>();
    let frame = &*shown.frame;
    // The copy asks for its first label after it has copied the commands.
    let mut copied = false;
    let captured = sleep_copy::described(
        app::app()?,
        frame.presented(),
        &shown.receipt,
        None,
        Underlay::Standard,
        First::Now,
        out,
        &mut |c| {
            copied = true;
            Leaf::label((frame.label)(&*frame.owner, c.resource))
        },
    );
    copied.then_some(captured)
}

#[no_mangle]
unsafe extern "C" fn xp_xtc_chapters_replay(
    slot: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if slot.is_null() || visit.is_some() != out.is_null() || !xp_native_simple_current(slot) {
        return false;
    }
    if repeat && !out.is_null() {
        // No memory for the copy refuses the request. A copy that cannot be
        // captured falls back to one set of frozen rows.
        match copy(slot, out) {
            Some(false) => {}
            done => return done.is_some(),
        }
    }
    deliver(slot, visit, context, out)
}
