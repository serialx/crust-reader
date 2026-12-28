//! Bands is a stack loan. Only the shown list survives, in the activity's command tail
//! or in its unused hit bank.
use crate::app::presentation_source::Source;
pub(in crate::app) use crate::app::presentation_source::{Replay, Use};
#[cfg(all(feature = "display-uc8253", crust_shipping))]
use crate::app::{
    epub::children::list::HeaderSample,
    scene::{
        list::{
            layered::{Again, Window},
            sleep_copy::First,
        },
        shown_list::{self, Describe, ShownList, Update},
    },
    App,
};
use core::{ffi::c_void, mem::size_of, ptr};
use xp_ui::{ffi::SceneView, scene::Command};

type Raw = *mut c_void;

#[repr(C)]
pub(in crate::app) struct Bands {
    source: Source,
    pub(in crate::app) capacity: u16,
    pub(in crate::app) settings: bool,
    pub(in crate::app) save_error: bool,
    slot: Raw,
    visit: Use,
    context: Raw,
    rows: Raw,
    repeat: bool,
    #[cfg(all(feature = "display-uc8253", crust_shipping))]
    again: Option<Again>,
}

// The size of ShownList.
const SLOT: usize = 56;
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<[xp_ui::scene::Interaction; 4]>() >= SLOT);
#[cfg(all(feature = "display-uc8253", crust_shipping))]
#[cfg(any(not(crust_shipping), target_pointer_width = "32"))]
const _: () = assert!(size_of::<ShownList>() == SLOT);

impl Bands {
    #[inline]
    pub(in crate::app) fn new(
        owner: Raw,
        replay: Replay,
        capacity: u16,
        fallback: Raw,
        settings: bool,
    ) -> Self {
        Self {
            source: Source { owner, replay },
            capacity,
            settings,
            save_error: false,
            slot: fallback,
            visit: None,
            context: ptr::null_mut(),
            rows: ptr::null_mut(),
            repeat: false,
            #[cfg(all(feature = "display-uc8253", crust_shipping))]
            again: None,
        }
    }

    #[inline]
    pub(in crate::app) fn raw(&mut self) -> Raw {
        ptr::from_mut(self).cast()
    }

    // Called once after scene construction, including any arena growth.
    // Settings has no fallback.
    pub(in crate::app) unsafe fn record(raw: Raw, scene: &SceneView, capacity: u16) {
        let Some(bands) = raw.cast::<Self>().as_mut() else {
            return;
        };
        bands.capacity = capacity;
        if scene.commands.is_null() || scene.command_count == 0 || scene.command_count > capacity {
            bands.slot = ptr::null_mut();
            return;
        }
        if let Some(start) = capacity
            .checked_sub(SLOT.div_ceil(size_of::<Command>()) as u16)
            .filter(|&n| n >= scene.command_count)
        {
            bands.slot = scene.commands.cast_mut().add(start.into()).cast();
        } else if scene.interaction_count != 0 || bands.settings {
            bands.slot = ptr::null_mut();
        }
    }

    #[inline]
    pub(in crate::app) unsafe fn save_error(raw: Raw, failed: bool) {
        if let Some(bands) = raw.cast::<Self>().as_mut() {
            bands.save_error = failed;
        }
    }

    // Check the complete pair before casting the activity or reading
    // beyond the two-word prefix. RenderLock pins both until return.
    #[inline]
    pub(in crate::app) unsafe fn matches(live: *const c_void, owner: Raw, replay: Replay) -> bool {
        !owner.is_null()
            && live.cast::<Source>().as_ref().is_some_and(|source| {
                source.owner == owner && ptr::fn_addr_eq(source.replay, replay)
            })
    }
}

#[cfg(all(feature = "display-uc8253", crust_shipping))]
impl Bands {
    // The caller has checked this record with matches under the same lock.
    pub(in crate::app) unsafe fn borrow(
        &mut self,
        live: *const c_void,
        visit: Use,
        context: Raw,
        rows: Raw,
        repeat: bool,
    ) -> Option<u16> {
        if self.source.owner.is_null() || visit.is_some() != rows.is_null() {
            return None;
        }
        let count = (*live.cast::<ShownList>()).commands();
        if count == 0 || count > self.capacity {
            return None;
        }
        self.slot = live.cast_mut();
        self.visit = visit;
        self.context = context;
        self.rows = rows;
        self.repeat = repeat && !rows.is_null();
        Some(count)
    }

    /// Lend the list of `scene` to the panel. A list without a slot is shown, but not kept.
    pub(in crate::app) unsafe fn install(
        &self,
        app: &'static App,
        scene: &SceneView,
        screen: &mut impl Describe,
        sample: Option<HeaderSample>,
    ) -> Option<Update> {
        #[cfg(all(crust_shipping, target_pointer_width = "64"))]
        crate::require_slot::<ShownList, [u8; SLOT]>("koreader.shown_list");
        let window = if self.settings && !self.slot.is_null() {
            Window::Popups
        } else {
            Window::None
        };
        shown_list::install(app, commands(scene), screen, sample, window)
    }

    pub(in crate::app) unsafe fn finish(&self, update: Update, name: &str) {
        let source = Source { ..self.source };
        update.finish(self.slot.cast(), source, name);
    }

    /// Record the list for the request of `borrow`. The caller then calls `lend`.
    pub(in crate::app) unsafe fn replay(
        &mut self,
        app: &'static App,
        scene: &SceneView,
        screen: &mut impl Describe,
    ) -> bool {
        let shown = &mut *self.slot.cast::<ShownList>();
        let commands = commands(scene);
        if self.repeat {
            return shown_list::copy(app, commands, screen, shown, First::Now, self.rows);
        }
        self.again = shown_list::again(app, commands, screen, shown);
        self.again.is_some()
    }
}

#[cfg(all(feature = "display-uc8253", crust_shipping))]
unsafe fn commands(scene: &SceneView) -> &[Command] {
    if scene.command_count == 0 {
        return &[];
    }
    core::slice::from_raw_parts(scene.commands, scene.command_count.into())
}

impl Bands {
    /// Lend what `replay` has recorded. The labels of the screen are off the stack now.
    #[inline(always)]
    pub(in crate::app) unsafe fn lend(&mut self, recorded: bool) -> bool {
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        if let Some(again) = self.again.take() {
            let shown = &mut *self.slot.cast::<ShownList>();
            return shown_list::lend(again, shown, self.visit, self.context, self.rows);
        }
        recorded
    }
}

#[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
impl Bands {
    // These builds record no list, so nothing can be lent.
    pub(in crate::app) unsafe fn borrow(
        &mut self,
        _: *const c_void,
        _: Use,
        _: Raw,
        _: Raw,
        _: bool,
    ) -> Option<u16> {
        None
    }
}
