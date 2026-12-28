//! The bands of Home on the X3: its first paint, its replay and the copy for sleep.
use super::{home_books, view, Bitmap, Command, Home, PaintContext, Rect, Resource};
use crate::app::{
    column_damage::History,
    epub::children::list::HeaderSample,
    presentation_source::{xp_native_recorded_source, Source},
    scene::list::{
        layered::{self, Installed, Published, Style, Underlay, Window},
        leaves::{self, Custom, Header, Leaf},
        memo::Memo,
        sleep_copy::{self, First},
        Use,
    },
};
use crate::{
    font_registry::Owner,
    ui_plan::{files, Plan, Recorder},
};
use core::{
    ffi::c_void,
    ptr::{self, NonNull},
};

mod art;
mod navigation;
pub(super) use navigation::handoff;

type Raw = *mut c_void;

/// The shown Home. The render lock pins it in the arena of Home until `forget`.
#[repr(C)]
pub(super) struct Slot {
    source: Source,
    memo: Memo,
}
#[cfg(any(not(crust_shipping), target_pointer_width = "32"))]
const _: () = {
    assert!(size_of::<Slot>() <= size_of::<[Command; 2]>());
    assert!(align_of::<Slot>() <= align_of::<Command>());
};

extern "C" {
    /// Show a source again without its popups. app/scene/shown.rs.
    fn xp_screen_redraw(shown: *const Source) -> bool;
}

pub(super) struct Metrics(*const Owner);

impl Metrics {
    fn epoch(&self) -> u32 {
        unsafe { (*(*self.0).registry.generation).load(core::sync::atomic::Ordering::Acquire) }
    }
    pub(super) fn previous(&self, commands: &[Command]) -> Command {
        let epoch = self.epoch();
        commands
            .first()
            .filter(|c| c.generation != 0 && c.generation == epoch)
            .copied()
            .unwrap_or_default()
    }
    pub(super) fn begin(home: &Home) -> Option<Self> {
        // The render lock covers menu fitting, recording and binding.
        unsafe {
            let owner = home.services.font_owner.get().cast();
            files::xp_font_files_begin(owner).then(|| Self(owner))
        }
    }
}

impl Drop for Metrics {
    fn drop(&mut self) {
        unsafe { files::xp_font_files_cancel(self.0) }
    }
}

/// What the recorder of Home reads. Every resource is resolved before the recording returns.
struct Recording<'a, 'b> {
    frame: &'a mut PaintContext<'b>,
    sample: &'a mut Option<HeaderSample>,
    cut: *mut Command,
}

impl Recording<'_, '_> {
    fn recorder(&mut self) -> Recorder {
        Recorder {
            context: ptr::from_mut(self).cast(),
            valid: Some(known),
            resource: Some(leaf),
            preview: ptr::null_mut(),
        }
    }
}

unsafe extern "C" fn known(raw: Raw, handle: u32, generation: u32) -> bool {
    let recording = &mut *raw.cast::<Recording>();
    PaintContext::valid(
        ptr::from_mut(&mut *recording.frame).cast(),
        handle,
        generation,
    ) != 0
}

unsafe extern "C" fn leaf(
    raw: Raw,
    plan: *mut Plan,
    c: &Command,
    clip: Rect,
    _: *const u8,
    _: usize,
) -> bool {
    let r = &mut *raw.cast::<Recording>();
    let Some(leaf) = art::leaf(r.frame, c.resource, r.cut) else {
        return false;
    };
    match &leaf {
        // A copy has released the masks of the visit, so it reads its covers again.
        Leaf::Custom(own) => art::record(Some(&mut r.frame.state.masks), own, &mut *plan, c, clip),
        _ => leaves::draw(plan, c, clip, &leaf, r.sample),
    }
}

use crust_app::scene::with_scene;

/// Home on the panel before its refresh. A drop shows nothing.
pub(super) struct Presentation {
    installed: Installed,
    slot: *mut Slot,
}

impl Presentation {
    /// Publish Home after its refresh, if the panel took every row.
    pub(super) fn finish(self) {
        unsafe {
            let source = ptr::addr_of!((*self.slot).source).cast();
            Memo::finish(
                ptr::addr_of_mut!((*self.slot).memo),
                self.installed,
                source,
                "Home",
            )
        }
    }
}

// Check renderer identity before reading even the Home arena address.
// Inlining this guard keeps the linked X3 Wi-Fi toast routes at their ceilings.
#[inline(always)]
unsafe fn current(owner: *const Home) -> Option<NonNull<Slot>> {
    let shown = NonNull::new(xp_native_recorded_source().cast_mut())?;
    let source = shown.as_ref();
    if source.owner.cast_const() != owner.cast()
        || source.replay as usize != xp_home_replay as *const () as usize
    {
        return None;
    }
    (shown.as_ptr().cast() == (*owner).receipt.get()).then(|| shown.cast())
}

/// Remove the progress popup of a cover that did not load.
#[inline(never)]
pub(super) fn restore_cover_underlay(home: &Home) {
    unsafe {
        let Some(slot) = current(home) else { return };
        let receipt = ptr::addr_of_mut!((*slot.as_ptr()).memo.receipt);
        let shown = receipt.read();
        receipt.write(shown.without_popups());
        if !xp_screen_redraw(slot.as_ptr().cast()) {
            receipt.write(shown);
        }
    }
}

pub(super) fn forget(home: &Home) {
    crate::app::scene::shown_list::withdraw(home.receipt.get());
}

pub(super) unsafe fn prepare(
    commands: &[Command],
    frame: &mut PaintContext<'_>,
    home: &Home,
    history: &mut History,
    cut: Option<(&mut Command, &Metrics)>,
) -> Option<Presentation> {
    // Receipt reserves the complete Slot on both pointer widths. The source
    // remains pinned in Home until withdrawal.
    let slot = home.receipt.get().cast::<Slot>();
    slot.write(Slot {
        source: Source {
            owner: ptr::from_ref(home).cast_mut().cast(),
            replay: xp_home_replay,
        },
        memo: Memo::default(),
    });
    let (cut, fonts) = cut.map_or((ptr::null_mut(), None), |(cut, fonts)| {
        (ptr::from_mut(cut), Some(fonts))
    });
    let mut recording = Recording {
        frame,
        sample: &mut (*slot).memo.sample,
        cut,
    };
    let app = crate::app::app()?;
    let installed = with_scene(commands, |scene| {
        layered::prepare(
            app,
            scene,
            &recording.recorder(),
            Style::PLAIN,
            Window::ListOnly,
            history,
        )
    })
    .ok()?;
    if let Some(fonts) = fonts {
        // A title measured with a missing glyph is fitted again.
        if installed.partial() {
            cut.write(Command::default());
        }
        (*cut).generation = fonts.epoch();
    }
    Some(Presentation { installed, slot })
}

#[no_mangle]
unsafe extern "C" fn xp_home_replay(
    owner: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if owner.is_null() || visit.is_some() != out.is_null() {
        return false;
    }
    let Some(slot) = current(owner.cast()) else {
        return false;
    };
    let Slot { source, memo } = &mut *slot.as_ptr();
    let home = &*owner.cast::<Home>();
    if !out.is_null() {
        home.release_masks();
    }
    // A failed sleep copy can still supply one frozen plan.
    if repeat && !out.is_null() && copy(home, memo, out) {
        return true;
    }
    let published = Published {
        receipt: &mut memo.receipt,
        source: ptr::from_ref(source).cast(),
        signature: memo.signature,
        popups: true,
    };
    replay(home, published, &mut memo.sample, visit, context, out)
}

impl Home {
    /// The commands of the shown frame with the operands behind them.
    unsafe fn shown(&self, count: u16) -> Option<(&[Command], PaintContext<'_>)> {
        let frame = &mut *self.render.get();
        let commands = frame.commands.get(..usize::from(count))?;
        let context = PaintContext {
            state: &mut frame.paint,
            identities: &*self.identities.get(),
            services: self.services,
        };
        (!commands.is_empty()).then_some((commands, context))
    }
}

#[inline(never)]
unsafe fn copy(home: &Home, memo: &Memo, out: Raw) -> bool {
    let Some((commands, mut frame)) = home.shown(memo.receipt.commands) else {
        return false;
    };
    let Some(app) = crate::app::app() else {
        return false;
    };
    sleep_copy::described(
        app,
        commands,
        &memo.receipt,
        memo.sample,
        Underlay::Standard,
        First::Now,
        out,
        &mut |c| art::leaf(&mut frame, c.resource, ptr::null_mut()),
    )
}

#[inline(never)]
unsafe fn replay(
    home: &Home,
    published: Published<'_>,
    sample: &mut Option<HeaderSample>,
    visit: Use,
    context: Raw,
    out: Raw,
) -> bool {
    let Some((commands, mut frame)) = home.shown(published.receipt.commands) else {
        return false;
    };
    let Some(app) = crate::app::app() else {
        return false;
    };
    let mut recording = Recording {
        frame: &mut frame,
        sample,
        cut: ptr::null_mut(),
    };
    with_scene(commands, |scene| {
        layered::replay(
            app,
            scene,
            &recording.recorder(),
            Style::PLAIN,
            published,
            visit,
            context,
            out,
        )
    })
    .is_ok()
}

// Keep the device's arena budget. A native pointer must never be squeezed
// into the two 32-byte commands reserved by the 32-bit firmware.
#[cfg(target_pointer_width = "32")]
pub(super) type Receipt = [Command; 2];
#[cfg(target_pointer_width = "64")]
pub(super) type Receipt = Slot;
#[cfg(target_pointer_width = "64")]
crate::app::scene::shown_list::starts_with_source!(Slot: source);
