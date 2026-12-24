//! The picture of the keyboard, and the image that repeats it.
//!
//! The current keyboard lends its image under the render lock. A copy for sleep owns the
//! image, so it can record the keys again when the activity and the pixels are gone.
extern crate alloc;
use super::*;
use crate::app::{
    epub::children::list::HeaderSample,
    scene::{
        list::{
            layered::{self, Again, Style, Window},
            leaves::{self, Header, Leaf},
            record,
            sleep_copy::{self, First},
            Use,
        },
        shown_list::{self, Loan, Publish, Slot},
    },
    Target,
};
use crate::ui_plan::{xp_ui_plan_ready, Plan, Recorder};
use alloc::boxed::Box;
use xp_ui::{
    keyboard::owner::{KeyPainter, KeyboardImage},
    scene::Kind,
};

type Raw = *mut c_void;
const HEADER: u32 = 1;

static SCREEN: shown_list::Screen = shown_list::Screen {
    name: "Keyboard",
    replay: xp_keyboard_replay,
    window: Window::Keyboard,
    publish: Publish::Complete,
};

/// The keys paint through the native renderer. The header keeps its status.
struct Leaves<'a> {
    title: &'a [u8],
    keys: &'a mut dyn Resources,
    status: Option<HeaderSample>,
}
impl Leaves<'_> {
    fn recorder(&mut self) -> Recorder {
        Recorder {
            context: ptr::from_mut(self).cast(),
            valid: Some(xp_keyboard_valid),
            resource: Some(xp_keyboard_leaf),
            preview: ptr::null_mut(),
        }
    }
}
unsafe extern "C" fn xp_keyboard_valid(context: Raw, handle: u32, generation: u32) -> bool {
    (*context.cast::<Leaves<'_>>())
        .keys
        .valid(handle, generation)
}
unsafe extern "C" fn xp_keyboard_leaf(
    context: Raw,
    plan: *mut Plan,
    command: &Command,
    clip: Rect,
    text: *const u8,
    len: usize,
) -> bool {
    let this = &mut *context.cast::<Leaves<'_>>();
    let leaf = if command.kind == Kind::Text as u8 {
        Leaf::Text(abi::Text { data: text, len })
    } else if command.resource == HEADER {
        Leaf::Header(Header::titled(this.title.as_ptr()))
    } else {
        leaves::scoped(plan, Some(&clip), || this.keys.paint(command, clip));
        return xp_ui_plan_ready(&*plan);
    };
    leaves::draw(plan, command, clip, &leaf, &mut this.status)
}

/// Lend the keyboard to the panel. `hardware` starts with the record of the picture.
#[inline(never)]
pub(super) unsafe fn show<'a>(
    app: &'static App,
    scene: &'a Scene<'_>,
    title: &[u8],
    keys: &mut dyn Resources,
    hardware: Raw,
) -> Option<Loan<'a>> {
    // Tips measure spaces before their glyphs are bound.
    let _files = record::space(paint::small_font());
    let mut leaves = Leaves {
        title,
        keys,
        status: None,
    };
    let recorder = leaves.recorder();
    let slot = hardware.cast::<Slot>();
    let update = shown_list::open(app, scene, &recorder, None, slot, &SCREEN)?;
    (*slot).status = leaves.status;
    Some(update)
}

struct Image {
    keys: Box<KeyboardImage<NativeMemory>>,
    status: Option<HeaderSample>,
}
static COPY: sleep_copy::Screen = sleep_copy::Screen {
    record: xp_keyboard_copy_record,
    destroy: xp_keyboard_copy_destroy,
};

// The renderer pins the source under the render lock. Only the current keyboard may
// supply the record and the matching image. A visitor gets the copied rows too.
#[no_mangle]
unsafe extern "C" fn xp_keyboard_replay(
    raw: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    _repeat: bool,
) -> bool {
    if visit.is_some() != out.is_null() {
        return false;
    }
    let Some(app) = app() else { return false };
    let Some(Target::Keyboard(keyboard)) = app.navigation.current() else {
        return false;
    };
    let keyboard = keyboard.as_ref();
    if keyboard.host().object.as_ptr() != raw {
        return false;
    }
    let shown = &*raw.cast::<Slot>();
    shown_list::deliver(visit, context, out, |rows| {
        let image = || {
            Some(Image {
                keys: keyboard.last_image()?,
                status: shown.status,
            })
        };
        sleep_copy::capture(
            app,
            &COPY,
            &shown.receipt,
            ptr::null_mut(),
            First::Now,
            rows,
            image,
        )
    })
}

#[no_mangle]
unsafe extern "C" fn xp_keyboard_copy_destroy(copy: Raw) {
    sleep_copy::destroy::<Image>(copy)
}

#[no_mangle]
unsafe extern "C" fn xp_keyboard_copy_record(copy: *const c_void, out: Raw) {
    let (copy, image) = sleep_copy::value::<Image>(copy);
    let app = copy.app();
    let out = &mut *out.cast::<Option<Again>>();
    image.keys.rebuild(
        &xp_keyboard_layouts(),
        &metrics(app.resources),
        &Painter(app.resources),
        |scene, title, keys| {
            let _files = record::space(paint::small_font());
            let mut leaves = Leaves {
                title,
                keys,
                status: image.status,
            };
            let recorder = leaves.recorder();
            *out = layered::reproduce(app, scene, &recorder, Style::PLAIN, copy.receipt(), 0).ok();
        },
    );
}

struct Painter(&'static abi::Resources);
impl KeyPainter for Painter {
    fn draw_chrome(&self, c: &Command, clip: Rect, title: &[u8]) {
        unsafe { chrome(self.0, ptr::null_mut(), c, clip, title) };
    }
    fn draw_key(&self, c: &Command, key: &PaintKey, layout: u8, symbols: bool, abc: bool) {
        unsafe { paint::key(self.0, c, key, layout, symbols, abc) };
    }
    fn draw_text(&self, c: &Command, clip: Rect, text: &[u8]) {
        unsafe { self.0.draw_text(c, clip, abi::Text::from_terminated(text)) };
    }
}
