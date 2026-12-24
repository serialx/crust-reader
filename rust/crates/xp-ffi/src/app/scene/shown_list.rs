//! A list that its screen describes leaf by leaf, with the record of its shown picture.
//! The live list, its replay and its sleep copy read the same description. The caller
//! holds the render lock, which pins the commands and the texts of the leaves.
use super::list::{
    layered::{self, Again, Installed, Style, Underlay, Window},
    leaves::{self, Leaf},
    memo::Memo,
    sleep_copy::{self, First},
    Use,
};
use crate::{
    app::{
        epub::children::list::HeaderSample, presentation_source::Source,
        startup::replay::xp_native_simple_current, App,
    },
    ui_plan::{Plan, Recorder},
};
use core::{ffi::c_void, ptr};
use xp_ui::scene::{Command, Rect, Refresh, Scene};

type Raw = *mut c_void;

/// What the leaves of one screen read.
pub(in crate::app) trait Describe {
    /// Glyphs that a popup above the list can need.
    fn underlay(&self) -> Underlay {
        Underlay::Standard
    }
    /// None refuses the picture. The texts live until the next call or longer.
    unsafe fn leaf(&mut self, command: &Command) -> Option<Leaf>;
}

/// The picture that the panel shows. Its address is the source of the screen.
#[repr(C)]
pub(in crate::app) struct ShownList {
    source: Source,
    memo: Memo,
}

struct Leaves<'a, T> {
    screen: &'a mut T,
    sample: &'a mut Option<HeaderSample>,
}
impl<T: Describe> Leaves<'_, T> {
    fn recorder(&mut self) -> Recorder {
        Recorder {
            context: ptr::from_mut(self).cast(),
            valid: Some(known),
            resource: Some(leaf::<T>),
            preview: ptr::null_mut(),
        }
    }
}
// An unknown handle has no leaf, which refuses the picture as well.
unsafe extern "C" fn known(_: Raw, handle: u32, generation: u32) -> bool {
    handle != 0 && generation == 1
}
unsafe extern "C" fn leaf<T: Describe>(
    raw: Raw,
    plan: *mut Plan,
    command: &Command,
    clip: Rect,
    _: *const u8,
    _: usize,
) -> bool {
    let leaves = &mut *raw.cast::<Leaves<'_, T>>();
    leaves
        .screen
        .leaf(command)
        .is_some_and(|leaf| leaves::draw(plan, command, clip, &leaf, leaves.sample))
}

fn style(screen: &impl Describe) -> Style {
    Style {
        underlay: screen.underlay(),
        ..Style::PLAIN
    }
}
fn scene(commands: &[Command]) -> Scene<'_> {
    Scene {
        commands,
        text: &[],
        interactions: &[],
        generation: 1,
        refresh: Refresh::None,
    }
}

/// A list on the loan of the panel, before its refresh ends.
pub(in crate::app) struct Update {
    installed: Installed,
    sample: Option<HeaderSample>,
}

/// Record the list and lend it to the panel. The caller refreshes, then calls `finish`.
/// `sample` is the status of a header that the panel shows already.
pub(in crate::app) unsafe fn install<T: Describe>(
    app: &'static App,
    commands: &[Command],
    screen: &mut T,
    mut sample: Option<HeaderSample>,
    window: Window,
) -> Option<Update> {
    let style = style(screen);
    let mut leaves = Leaves {
        screen,
        sample: &mut sample,
    };
    let recorder = leaves.recorder();
    let installed = layered::prepare(
        app,
        &scene(commands),
        &recorder,
        style,
        window,
        ptr::null_mut(),
    )
    .ok()?;
    Some(Update { installed, sample })
}

impl Update {
    /// True means that a refresh of `region` is enough. `previous` is the digest that the
    /// shown list has around the same region.
    pub(in crate::app) unsafe fn progress(&mut self, region: Rect, previous: u32) -> bool {
        self.installed.progress(region, previous)
    }

    /// End the update after its refresh. A complete list becomes the source of the screen,
    /// if it has a slot.
    #[inline(never)]
    pub(in crate::app) unsafe fn finish(self, slot: *mut ShownList, source: Source, name: &str) {
        let mut unpublished = Memo::default();
        let (memo, source) = if slot.is_null() {
            (&raw mut unpublished, ptr::null())
        } else {
            (&raw mut (*slot).source).write(source);
            (&raw mut (*slot).memo, (&raw const (*slot).source).cast())
        };
        memo.write(Memo {
            sample: self.sample,
            ..Memo::default()
        });
        Memo::finish(memo, self.installed, source, name);
    }
}

impl ShownList {
    pub(in crate::app) fn commands(&self) -> u16 {
        self.memo.receipt.commands
    }
    pub(in crate::app) fn memo(&self) -> &Memo {
        &self.memo
    }
}

/// The slot, if its picture is on the panel and the request is a visit or a copy.
pub(in crate::app) unsafe fn current<'a>(
    raw: Raw,
    visit: Use,
    out: Raw,
) -> Option<&'a mut ShownList> {
    (!raw.is_null() && visit.is_some() == out.is_null() && xp_native_simple_current(raw))
        .then(|| &mut *raw.cast())
}

/// `DetachedRows::forSleep`: sleep may own compact operands instead of pixels.
pub(in crate::app) unsafe fn for_sleep(out: Raw) -> bool {
    !out.is_null() && *out.cast::<bool>().add(1)
}

/// Record the picture of a copy again, for a screen with its own `sleep_copy::Screen`.
pub(in crate::app) unsafe fn reproduce<T: Describe>(
    copy: &sleep_copy::Copy,
    commands: &[Command],
    screen: &mut T,
    mut sample: Option<HeaderSample>,
) -> Option<Again> {
    let style = style(screen);
    let mut leaves = Leaves {
        screen,
        sample: &mut sample,
    };
    let recorder = leaves.recorder();
    layered::reproduce(
        copy.app(),
        &scene(commands),
        &recorder,
        style,
        copy.receipt(),
        0,
    )
    .ok()
}

/// Record the shown list again. `screen` can go before `lend`, which can be deep in the
/// stack of the visitor.
#[inline(never)]
pub(in crate::app) unsafe fn again<T: Describe>(
    app: &'static App,
    commands: &[Command],
    screen: &mut T,
    shown: &mut ShownList,
) -> Option<Again> {
    let memo = &mut shown.memo;
    let style = style(screen);
    let mut leaves = Leaves {
        screen,
        sample: &mut memo.sample,
    };
    let recorder = leaves.recorder();
    layered::reproduce(
        app,
        &scene(commands),
        &recorder,
        style,
        &memo.receipt,
        memo.signature,
    )
    .ok()
}

/// Lend the rows of `again` for one visit, or give them to `out`.
pub(in crate::app) unsafe fn lend(
    again: Again,
    shown: &mut ShownList,
    visit: Use,
    context: Raw,
    out: Raw,
) -> bool {
    let source = (&raw mut shown.source).cast();
    again
        .lend(shown.memo.published(source), visit, context, out)
        .is_ok()
}

/// Give `out` rows that own the commands and the leaves, so they can drop and repeat
/// their pixels.
#[inline(always)]
pub(in crate::app) unsafe fn copy<T: Describe>(
    app: &'static App,
    commands: &[Command],
    screen: &mut T,
    shown: &ShownList,
    first: First,
    out: Raw,
) -> bool {
    let memo = &shown.memo;
    sleep_copy::described(
        app,
        commands,
        &memo.receipt,
        memo.sample,
        screen.underlay(),
        first,
        out,
        &mut |command| screen.leaf(command),
    )
}
