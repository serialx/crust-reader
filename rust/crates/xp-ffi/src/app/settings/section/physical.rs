//! Synchronous loans from XP_SECTION_PHYSICAL. The schema owns all variable
//! label storage. The field pointers themselves refer to the settings singleton.
use super::*;
use crate::{dictionary::registry, plugin};

#[repr(C)]
#[derive(Copy, Clone)]
pub(super) struct FieldRef {
    pub value: *mut u8,
    pub labels: *const u16,
    pub name: u16,
    pub kind: u8,
    pub count: u8,
    pub min: u8,
    pub max: u8,
    pub step: u8,
    pub code_offset: u8,
}
#[repr(C)]
pub(super) struct Schema {
    pub descriptors: *const Descriptor,
    pub fields: *const FieldRef,
    pub count: usize,
    pub dictionaries: usize,
    pub codes: *const u8,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Buttons {
    pub front: [*mut u8; 4],
    pub layouts: *mut u16,
    pub order: [u8; 4],
    pub language: u8,
    pub theme: u8,
    pub padding: i16,
}

#[repr(C)]
pub(super) struct Facts {
    pub screen: *mut u8,
    pub resume: *mut u8,
    pub minutes: *mut u8,
    pub plugins: *mut u8,
    pub prompt_hidden: *mut u8,
    pub metadata: *mut u8,
    pub dictionary: *mut c_char,
    pub ui_font: *mut c_char,
    pub actions: *const u16,
    pub titles: *const u16,
    pub fonts: [i32; 3],
    pub calibration: u16,
    pub prompt: u16,
    pub measuring: u16,
    pub caps: u8,
    pub touch: bool,
    pub footnotes: bool,
    pub edge_buttons: bool,
}

#[repr(C)]
struct Snapshot {
    section: Facts,
    buttons: Buttons,
}

type Raw = *mut c_void;
#[repr(C)]
pub(super) struct Physical {
    facts: unsafe extern "C" fn(*mut Snapshot),
    open: unsafe extern "C" fn(*mut registry::Registry) -> Raw,
    collect: unsafe extern "C" fn(Raw, *mut Schema) -> bool,
    pub folder: unsafe extern "C" fn(Raw, usize) -> *const c_char,
    close: unsafe extern "C" fn(Raw),
    pub number: unsafe extern "C" fn(*mut c_char, *const c_char, u32),
    pub active_font: unsafe extern "C" fn() -> *const c_char,
    pub font_bound: unsafe extern "C" fn(*const c_char, bool, bool),
    pub disconnect: unsafe extern "C" fn() -> bool,
    pub prepare_restart: unsafe extern "C" fn() -> bool,
    pub restart: unsafe extern "C" fn(),
    pub calibrate: unsafe extern "C" fn() -> bool,
    pub option: unsafe extern "C" fn(Raw, u32) -> *const c_char,
    pub clear: unsafe extern "C" fn(),
    scan: unsafe extern "C" fn(Raw, *const plugin::Roots, *mut plugin::Locations),
    finish_scan: unsafe extern "C" fn(Raw) -> usize,
    plugin: unsafe extern "C" fn(Raw, usize, *mut bool, *mut bool, *mut bool) -> bool,
    keep: unsafe extern "C" fn(Raw, usize, usize),
    subscriptions:
        unsafe extern "C" fn(Raw, usize, *mut plugin::Subscriptions) -> *mut plugin::Subscriber,
    release_plugins: unsafe extern "C" fn(Raw),
}
extern "C" {
    pub(super) static XP_SECTION_PHYSICAL: Physical;
}

pub(super) fn facts() -> Facts {
    sample().section
}

pub(super) fn buttons() -> Buttons {
    // A previous language child may have changed the derived layout.
    sample().buttons
}

#[inline(never)]
fn sample() -> Snapshot {
    let mut facts = MaybeUninit::uninit();
    unsafe {
        (XP_SECTION_PHYSICAL.facts)(facts.as_mut_ptr());
        facts.assume_init()
    }
}
pub(super) struct Loan(pub Raw);
impl Drop for Loan {
    fn drop(&mut self) {
        unsafe { (XP_SECTION_PHYSICAL.close)(self.0) }
    }
}
impl Loan {
    #[inline(never)]
    pub unsafe fn open(reader: bool) -> Option<(Self, Schema)> {
        let p = &XP_SECTION_PHYSICAL;
        let mut io = MaybeUninit::uninit();
        let raw = (p.open)(if reader {
            io.as_mut_ptr()
        } else {
            ptr::null_mut()
        });
        if raw.is_null() {
            return None;
        }
        let owner = Self(raw);
        if reader {
            registry::xp_dictionary_registry(io.as_ptr(), ptr::null(), 0, true);
        }
        let mut schema = MaybeUninit::uninit();
        if !(p.collect)(raw, schema.as_mut_ptr()) {
            return None;
        }
        Some((owner, schema.assume_init()))
    }
}

// Reuse the native directory and manifest services, in the same order as
// scanPlugins and refreshSubscriptions. Each phase destroys its previous loan.
#[inline(never)]
pub(super) unsafe fn subscriptions(enabled: bool) {
    let p = &XP_SECTION_PHYSICAL;
    let mut storage = MaybeUninit::<[usize; 96]>::uninit();
    let raw = storage.as_mut_ptr().cast();
    let mut ops = MaybeUninit::uninit();
    (p.scan)(
        raw,
        if enabled {
            &plugin::xp_plugin_roots
        } else {
            ptr::null()
        },
        ops.as_mut_ptr(),
    );
    if enabled {
        plugin::xp_plugin_scan(ops.as_ptr(), false);
    }
    let mut kept = 0;
    for i in 0..(p.finish_scan)(raw) {
        let (mut js, mut device, mut manifest) = (false, false, false);
        let quarantined = (p.plugin)(raw, i, &mut js, &mut device, &mut manifest);
        if plugin::xp_plugin_discoverable(quarantined, js, device, manifest) {
            if kept != i {
                (p.keep)(raw, kept, i);
            }
            kept += 1;
        }
    }
    let mut ops = MaybeUninit::uninit();
    let table = (p.subscriptions)(raw, kept, ops.as_mut_ptr());
    plugin::xp_plugin_subscriptions(table.cast(), ops.as_ptr());
    (p.release_plugins)(raw);
}
