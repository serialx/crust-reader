use std::{env, fs};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("none") {
        return;
    }
    let recipe = "../target/native/link.txt";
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
