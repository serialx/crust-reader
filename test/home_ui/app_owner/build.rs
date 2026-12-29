// The owner harness uses the firmware's plugin event names and bounds.
#[allow(dead_code)]
#[path = "../../../rust/crates/xp-ffi/build.rs"]
mod ffi;

fn main() {
    // settings_family also exercises the vector board (publisher choices).
    // The separate app_owner harness keeps its own board configuration.
    if std::env::var("CARGO_PKG_NAME").as_deref() == Ok("xp-ffi-tests") {
        settings_admission();
        if std::env::var_os("CARGO_FEATURE_APP_TEST").is_none() {
            println!("cargo:rustc-cfg=feature=\"vector-fonts\"");
        }
    }
    ffi::generate_plugin_contract("../../../rust/crates/xp-ffi/include/xp_plugin_contract.def");
}

// Compile the two unmodified dispatch functions against the settings_root
// fixture. Keep the board cfg on withdrawal so it also runs in the X3 probe.
fn settings_admission() {
    let path = "../../crates/xp-ffi/src/app/settings.rs";
    println!("cargo:rerun-if-changed={path}");
    let source = std::fs::read_to_string(path).expect("read Settings adapter");
    let mut adapter = String::new();
    for name in ["enter", "render"] {
        let signature = format!("pub(super) fn {name}(root: &Settings)");
        let start = source.find(&signature).expect("Settings dispatch function");
        let body = &source[start..];
        let end = body.find("\n}").expect("end of dispatch function");
        adapter.push_str(&body[..end + 2]);
        adapter.push('\n');
    }
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("settings_admission.rs"), adapter).unwrap();
}
