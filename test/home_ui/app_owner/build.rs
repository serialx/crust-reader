// The owner harness uses the firmware's plugin event names and bounds.
#[allow(dead_code)]
#[path = "../../../rust/crates/xp-ffi/build.rs"]
mod ffi;

fn main() {
    ffi::generate_plugin_contract("../../../rust/crates/xp-ffi/include/xp_plugin_contract.def");
}
