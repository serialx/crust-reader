//! The hit bank released by publish() holds the displayed receipt. The next
//! draw forgets it before it writes hits into that bank. Every call here runs
//! under the render lock, which also pins the frame and the chapter names.
use super::{cuts::Cuts, *};
use crate::app::{
    resources::Buffer,
    scene::{self, list::Use, SimpleScreen},
    startup::replay::{xp_native_simple_current, Binding, Delivery, Receipt},
};
use core::{mem::align_of, slice};
use xp_ui::{ffi::Paint, scene::Kind};

type Raw = *mut c_void;

#[repr(C)]
pub(super) struct Shown {
    receipt: Receipt,
    frame: *const Frame,
}
type Bank = [Interaction; 32];
const _: () = {
    assert!(size_of::<Shown>() <= size_of::<Bank>() && align_of::<Shown>() <= align_of::<Bank>());
    assert!(core::mem::offset_of!(Shown, frame) == size_of::<Receipt>());
};
// forget_command_source takes the bank as a range of commands.
const SPAN: usize = size_of::<Bank>() / size_of::<Command>();

fn binding(slot: Raw) -> Binding {
    Binding {
        slot,
        replay: xp_xtc_chapters_replay,
        delivery: ptr::null_mut(),
    }
}

// Only the label callback reads the context. Native supplies both paint hooks.
fn paint(frame: &Frame) -> Paint {
    Paint {
        context: ptr::from_ref(frame).cast_mut().cast(),
        clear: None,
        text: None,
        resource_valid: None,
        resource: None,
    }
}

impl Frame {
    unsafe fn presented(&self) -> &[Command] {
        let count = usize::from(self.presented.get());
        (*self.commands.get()).get(..count).unwrap_or_default()
    }

    /// The renderer may show another source by now. Forget only our own.
    pub(super) unsafe fn forget(&self) {
        let shown = self.shown.replace(ptr::null_mut());
        if !shown.is_null() {
            scene::forget_command_source((shown.cast(), SPAN));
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
}

impl Chapters {
    /// Prepare the list, publish the new hit bank, refresh, then put the
    /// receipt into the bank that input no longer reads.
    #[inline(never)]
    pub(super) unsafe fn present(
        &self,
        frame: &Frame,
        view: &SceneView,
        bank: usize,
        cuts: &mut Cuts,
    ) -> bool {
        let count = view.command_count;
        cuts.begin_at(slice::from_raw_parts(view.commands, count.into()));
        let shown = frame.hits[bank ^ 1].get().cast::<Shown>();
        let installed = scene::xp_native_simple_band_prepare(
            SimpleScreen::XtcChapters,
            ptr::from_mut(cuts).cast(),
            0,
            view,
            &paint(frame),
            ptr::from_mut(&mut binding(shown.cast())).cast(),
        );
        if installed.is_null() {
            return false;
        }
        self.publish();
        (app::app().unwrap().resources.refresh)(Refresh::Fast as u8);
        ptr::addr_of_mut!((*shown).frame).write(frame);
        frame.presented.set(count);
        frame.shown.set(shown);
        scene::xp_native_simple_band_release(installed);
        let commands = &mut *frame.commands.get();
        cuts.save(&mut commands[..count.into()], |id| self.named(id));
        true
    }
}

// One frame holds every operand that native borrows for a delivery. The list
// service compares the rebuilt pixels with the receipt before any visitor or
// detached owner receives them.
#[inline(never)]
unsafe extern "C" fn deliver(
    slot: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
    commands: *const Command,
) -> bool {
    let frame = &*(*slot.cast::<Shown>()).frame;
    let mut rows = Delivery {
        visit,
        context,
        out,
        repeat,
        delivered: false,
    };
    let mut binding = binding(slot);
    binding.delivery = &mut rows;
    let view = SceneView {
        commands,
        text: ptr::null(),
        interactions: ptr::null(),
        generation: 1,
        command_count: frame.presented.get(),
        text_len: 0,
        interaction_count: 0,
        refresh: Refresh::None as u8,
        reserved: 0,
    };
    // The delivery form never installs or returns an upload.
    scene::xp_native_simple_band_prepare(
        SimpleScreen::XtcChapters,
        ptr::null(),
        0,
        &view,
        &paint(frame),
        ptr::from_mut(&mut binding).cast(),
    );
    rows.delivered
}

// A repeatable copy owns its labels and commands. Its hints are ordinary
// text handles, because the copier rejects the hint kind. None means that
// there is no memory for the commands.
#[inline(never)]
unsafe fn repeatable(slot: Raw, out: Raw) -> Option<bool> {
    let commands = (*(*slot.cast::<Shown>()).frame).presented();
    let bytes = size_of_val(commands);
    let copy = Buffer::allocate(app::app()?.resources, app::abi::MEMORY_DEFAULT, bytes)?;
    let to = copy.as_ptr().cast::<Command>();
    to.copy_from_nonoverlapping(commands.as_ptr(), commands.len());
    for c in slice::from_raw_parts_mut(to, commands.len()) {
        if c.kind == Kind::HintText as u8 {
            c.kind = Kind::TextHandle as u8;
        }
    }
    Some(deliver(slot, None, ptr::null_mut(), out, true, to))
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
        match repeatable(slot, out) {
            Some(false) => {}
            done => return done.is_some(),
        }
    }
    let commands = (*(*slot.cast::<Shown>()).frame).commands.get();
    deliver(slot, visit, context, out, false, commands.cast())
}
