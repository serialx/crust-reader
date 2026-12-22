//! KOReaderBands is a stack loan. Only the source pair survives, in the
//! native list receipt in the activity's command tail or unused hit bank.
use core::{ffi::c_void, mem::size_of, ptr};
use xp_ui::{ffi::SceneView, scene::Command};

type Raw = *mut c_void;
pub(in crate::app) type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
pub(in crate::app) type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;

#[repr(C)]
struct Source {
    owner: Raw,
    replay: Option<Replay>,
}

#[repr(C)]
pub(in crate::app) struct Bands {
    source: Source,
    capacity: u16,
    settings: bool,
    save_error: bool,
    slot: Raw,
    original: *const c_void,
    visit: Use,
    context: Raw,
    rows: Raw,
    repeat: bool,
}

// The recorder owns the rest of the RV32 receipt, including its bit fields.
const RECEIPT: usize = 52;
const COMMAND_COUNT: usize = 28;
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(size_of::<Bands>() == 36 && core::mem::offset_of!(Bands, slot) == 12);
    assert!(core::mem::offset_of!(Bands, repeat) == 32);
    assert!(size_of::<[xp_ui::scene::Interaction; 4]>() >= RECEIPT);
};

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
            source: Source {
                owner,
                replay: Some(replay),
            },
            capacity,
            settings,
            save_error: false,
            slot: fallback,
            original: ptr::null(),
            visit: None,
            context: ptr::null_mut(),
            rows: ptr::null_mut(),
            repeat: false,
        }
    }

    #[inline]
    pub(in crate::app) fn raw(&mut self) -> Raw {
        ptr::from_mut(self).cast()
    }

    // Called once after scene construction, including any arena growth.
    // Settings reserves three additional RV32 pointers and has no fallback.
    pub(in crate::app) unsafe fn record(raw: Raw, scene: &SceneView, capacity: u16) {
        let Some(bands) = raw.cast::<Self>().as_mut() else {
            return;
        };
        bands.capacity = capacity;
        if scene.commands.is_null() || scene.command_count == 0 || scene.command_count > capacity {
            bands.slot = ptr::null_mut();
            return;
        }
        let slots =
            (RECEIPT + if bands.settings { 12 } else { 0 }).div_ceil(size_of::<Command>()) as u16;
        if let Some(start) = capacity
            .checked_sub(slots)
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
                source.owner == owner && source.replay.is_some_and(|f| ptr::fn_addr_eq(f, replay))
            })
    }

    // The caller has checked this receipt with matches under the same lock.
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
        let count = live.byte_add(COMMAND_COUNT).cast::<u16>().read();
        if count == 0 || count > self.capacity {
            return None;
        }
        self.original = live;
        self.visit = visit;
        self.context = context;
        self.rows = rows;
        self.repeat = repeat && !rows.is_null();
        Some(count)
    }
}
