//! Compiles the C++ reference shaper and the bridge files into one static library.
//!
//! `CXX` and `CXXFLAGS` are honoured. `OT_SHAPER_DIR` names another copy of the reference,
//! for example one with a planted difference.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn compiler() -> Command {
    let cxx = env::var("CXX").unwrap_or_else(|_| "c++".into());
    let mut words = cxx.split_whitespace();
    let mut command = Command::new(words.next().expect("CXX is empty"));
    command.args(words);
    command.args(
        env::var("CXXFLAGS")
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>(),
    );
    command.arg("-std=c++20");
    command
}

fn sources(directory: &Path) -> Vec<PathBuf> {
    println!("cargo:rerun-if-changed={}", directory.display());
    let mut files: Vec<_> = fs::read_dir(directory)
        .unwrap_or_else(|e| panic!("{}: {e}", directory.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "cpp"))
        .collect();
    files.sort();
    files
}

fn main() {
    for name in ["CXX", "CXXFLAGS", "OT_SHAPER_DIR", "COMPLEX_SHAPER_DIR"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let here = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let shaper = env::var_os("OT_SHAPER_DIR")
        .map_or_else(|| here.join("../shaper_reference/OtShaper"), PathBuf::from);
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let internal = env::var_os("CARGO_FEATURE_INTERNAL_MEMORY").is_some();

    let mut files = sources(&shaper);
    files.extend(sources(&here.join("bridge")));
    let service = env::var_os("COMPLEX_SHAPER_DIR")
        .map_or_else(|| here.join("../shaper_reference"), PathBuf::from);
    println!("cargo:rerun-if-changed={}", service.display());
    files.push(service.join("ComplexShaper.cpp"));
    files.push(here.join("../shaper_reference/Utf8Host.cpp"));
    println!("cargo:rerun-if-changed=../shaper_reference");
    let builds: Vec<_> = files
        .iter()
        .map(|file| {
            let object = out.join(file.file_name().unwrap()).with_extension("o");
            let child = compiler()
                .args(["-Os", "-g", "-Wall", "-Wextra", "-fPIC", "-c"])
                .arg("-I")
                .arg(&shaper)
                .arg("-I")
                .arg(here.join("../../rust/crates/xp-ffi/include"))
                .arg("-I")
                .arg(here.join("../complex_shaper/stubs"))
                .arg("-I")
                .arg(&service)
                .arg("-I")
                .arg(here.join("../shaper_reference"))
                .arg("-I")
                .arg(here.join("../../lib/EpdFont"))
                .arg("-I")
                .arg(here.join("../../lib/Utf8"))
                .args((!internal).then_some("-DBOARD_HAS_PSRAM"))
                .arg(file)
                .arg("-o")
                .arg(&object)
                .spawn()
                .expect("run the C++ compiler");
            (file, object, child)
        })
        .collect();
    let archive = out.join("libot_reference.a");
    let _ = fs::remove_file(&archive);
    let mut ar = Command::new("ar");
    ar.arg("crs").arg(&archive);
    for (file, object, mut child) in builds {
        assert!(
            child.wait().unwrap().success(),
            "compile {}",
            file.display()
        );
        ar.arg(object);
    }
    assert!(ar.status().expect("run ar").success());
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=ot_reference");

    // Only the compiler knows which C++ library its objects need: CI uses libc++ on Linux.
    let probe = out.join("probe.cpp");
    fs::write(&probe, "#include <cstddef>\n").unwrap();
    let macros = compiler().args(["-dM", "-E"]).arg(&probe).output().unwrap();
    assert!(macros.status.success());
    let libcxx = String::from_utf8_lossy(&macros.stdout).contains("_LIBCPP_VERSION");
    let library = if libcxx { "c++" } else { "stdc++" };
    println!("cargo:rustc-link-lib={library}");
}
