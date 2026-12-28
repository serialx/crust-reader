#![forbid(unsafe_code)]

fn main() {
    // The simulator sets --cfg crust_shipping only for its own Cargo invocation.
    println!("cargo:rustc-check-cfg=cfg(crust_shipping)");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        println!("cargo:rustc-cfg=crust_shipping");
    }
}
