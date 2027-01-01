use std::{env, fs, path::PathBuf, process::Command};

pub fn main() {
    let chip = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none");
    if chip || cfg!(feature = "tls-host") {
        for input in [
            "../tls",
            "../../scripts/patch_wolfssl.py",
            "../../platformio.ini",
            "../../freeink-sdk/libs/network/SecureNet/src/SecureClient.cpp",
        ] {
            println!("cargo:rerun-if-changed={input}");
        }
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("tls");
        let mut build = Command::new("python3.13");
        build.arg("../tls/build.py").arg(&out).arg("../..");
        if !chip {
            build.arg("--host");
        }
        assert!(build.status().expect("compile transport").success());
        println!("cargo:rustc-link-search=native={}", out.display());
        println!("cargo:rustc-link-lib=static=wolfssl");
    }
    if !chip {
        return;
    }
    println!("cargo:rerun-if-env-changed=CRUST_NATIVE");
    let native = env::var("CRUST_NATIVE").unwrap_or_else(|_| "../target/native".into());
    if env::var_os("CRUST_NATIVE").is_some() {
        let profile = std::path::Path::new(&native)
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        println!("cargo:rustc-env=CRUST_PROFILE={profile}");
    }
    if cfg!(feature = "power-trace") {
        println!("cargo:rustc-link-arg=--wrap=handle_interrupts");
    }
    let recipe = format!("{native}/link.txt");
    let recipe = recipe.as_str();
    for input in [
        recipe,
        "runtime.x",
        "../board/mapped.x",
        "../board/c61.x",
        "../board/s3.x",
        "../board/order.py",
        "../../scripts/c3_jump_layout.py",
    ] {
        println!("cargo:rerun-if-changed={input}");
    }
    if let Ok(inputs) = fs::read_to_string(recipe) {
        for arg in inputs.lines() {
            if arg.ends_with(".o") || arg.ends_with(".a") || arg.starts_with("-T/") {
                println!(
                    "cargo:rerun-if-changed={}",
                    arg.strip_prefix("-T").unwrap_or(arg)
                );
            }
            println!("cargo:rustc-link-arg={arg}");
        }
    }
}
