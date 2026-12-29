// The owner harness uses the firmware's plugin event names and bounds.
#[allow(dead_code)]
#[path = "../../../rust/crates/xp-ffi/build.rs"]
mod ffi;

fn main() {
    // settings_family also exercises the vector board (publisher choices).
    // The separate app_owner harness keeps its own board configuration.
    if std::env::var("CARGO_PKG_NAME").as_deref() == Ok("xp-ffi-tests")
        && std::env::var_os("CARGO_FEATURE_APP_TEST").is_none()
    {
        println!("cargo:rustc-cfg=feature=\"vector-fonts\"");
    }
    ffi::generate_plugin_contract("../../../rust/crates/xp-ffi/include/xp_plugin_contract.def");
}
