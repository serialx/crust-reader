use std::{env, fs};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("none") {
        return;
    }
    println!("cargo:rerun-if-env-changed=CRUST_NATIVE");
    let native = env::var("CRUST_NATIVE").unwrap_or_else(|_| "../target/native".into());
    if env::var_os("CARGO_FEATURE_BUFFERED").is_some() {
        let profile = std::path::Path::new(&native)
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        println!("cargo:rustc-env=CRUST_PROFILE={profile}");
    }
    let recipe = format!("{native}/link.txt");
    let recipe = recipe.as_str();
    for input in [
        recipe,
        "runtime.x",
        "order.py",
        "../../scripts/c3_jump_layout.py",
    ] {
        println!("cargo:rerun-if-changed={input}");
    }
    if let Ok(inputs) = fs::read_to_string(recipe) {
        for arg in inputs.lines() {
            if arg.ends_with(".o") || arg.ends_with(".a") {
                println!("cargo:rerun-if-changed={arg}");
            }
            println!("cargo:rustc-link-arg={arg}");
        }
    }
}
