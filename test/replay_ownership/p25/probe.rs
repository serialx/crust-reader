//! Bind the dialog record to the native world and export the calls the activity would make.
#[path = "recipe.rs"]
mod recipe;
#[path = "../../../rust/crates/xp-ui/src/scene.rs"]
#[allow(dead_code)]
mod scene;

use core::{ffi::c_void, ptr};
use recipe::*;
use scene::{Command, Kind};

type Raw = *mut c_void;
type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
// World.h checks this host size. The device receipt has 52 bytes.
type Receipt = [u64; 9];
#[repr(C)]
struct Delivery {
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
    delivered: bool,
}

extern "C" {
    fn p25_bands(percent: bool, commands: *const Command, count: u16, args: &mut Binding) -> Raw;
    fn p25_current(slot: Raw) -> bool;
    fn p25_keep(slot: Raw, body: *const u8, selection: u8);
    fn p25_retire(slot: Raw) -> Raw;
    fn p25_label(kind: Owner, owner: Raw, parent: Raw, handle: u32) -> *const u8;
}
struct World;
impl Services for World {
    const REPLAY: Replay = p25_replay;
    unsafe fn deliver(percent: bool, commands: *const Command, count: u16, args: &mut Binding) {
        p25_bands(percent, commands, count, args);
    }
    unsafe fn current(slot: Raw) -> bool {
        p25_current(slot)
    }
    unsafe fn keep(slot: Raw, body: *const u8, selection: u8) {
        p25_keep(slot, body, selection)
    }
    unsafe fn retire(slot: Raw) -> Raw {
        p25_retire(slot)
    }
    unsafe fn label(kind: Owner, owner: Raw, parent: Raw, handle: u32) -> *const u8 {
        p25_label(kind, owner, parent, handle)
    }
}

#[no_mangle]
unsafe extern "C" fn p25_replay(slot: Raw, visit: Use, context: Raw, out: Raw, _: bool) -> bool {
    replay::<World>(slot, visit, context, out)
}
#[no_mangle]
unsafe extern "C" fn p25_present(
    layout: Raw,
    commands: *const Command,
    count: u16,
    kind: u8,
    owner: Raw,
    parent: Raw,
) -> Raw {
    let kind = [Owner::Confirmation, Owner::Interval, Owner::Percent][usize::from(kind)];
    let commands = core::slice::from_raw_parts(commands, count.into());
    let facts = Operands {
        kind,
        owner,
        parent,
    };
    present::<World, _>(layout, commands, facts, |args| {
        p25_bands(kind == Owner::Percent, commands.as_ptr(), count, args)
    })
}
#[no_mangle]
unsafe extern "C" fn p25_begin(layout: Raw, delete: bool, retiring: i32) -> Raw {
    // NativeHost::begin_dialog passes the row only for a delete confirmation.
    begin::<World>(layout, u8::try_from(retiring).ok().filter(|_| delete))
}
