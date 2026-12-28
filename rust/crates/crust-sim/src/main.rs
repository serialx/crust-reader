//! Verify the cold boot and the loop task preempting its render on X3.
//! Preserve each task's complete order without reentering a live display request.
#![forbid(unsafe_code)]

use std::{io::Read, process::Command};

fn verify(trace: &str, interval: &str) -> Result<(), String> {
    let mut actual = trace.lines().filter_map(|line| {
        line.strip_prefix("call ")
            .or_else(|| line.strip_prefix("stop "))
    });
    for edge in interval.lines() {
        let mut row = edge.split('\t');
        let first = row.next().unwrap();
        let count: usize = row.next().unwrap().parse().unwrap();
        let name = row.next().unwrap();
        for i in 0..count {
            let observed = actual.next();
            if observed != Some(name) {
                return Err(format!(
                    "chip edge {first}, call {} of {count} expected {name}, observed {observed:?}",
                    i + 1
                ));
            }
        }
    }
    if let Some(extra) = actual.next() {
        return Err(format!("unexpected boundary call {extra}"));
    }
    Ok(())
}

fn settled(trace: &str) -> Result<(), String> {
    // Completion precedes the separate replay, withdrawal and process teardown tests.
    let (boot, _) = trace.split_once("render complete\n").ok_or("no render")?;
    let (start, rest) = boot.split_once("loop begin\n").ok_or("no loop task")?;
    let (loops, render) = rest
        .split_once("loop end\n")
        .ok_or("unfinished loop task")?;
    let mut expected = String::from(include_str!("../x3-o0-d0-boot/release.tsv"));
    expected.push_str(&include_str!("../x3-o0-d0-boot/idle.tsv").repeat(198));
    verify(loops, &expected)?;

    // On X3 the render task takes this lock in C++ before calling Rust.
    // The native scheduler takes it in Rust. Require that exact extra event.
    let (setup, power) = start
        .split_once("call render.lock\ncall xp_hal_power_lock\n")
        .ok_or("no scheduler lock")?;
    let main = format!("{setup}call xp_hal_power_lock\n{power}{render}");
    verify(&main, include_str!("../x3-o0-d0-boot/way.tsv"))
}

fn main() {
    let binary = std::env::args_os()
        .nth(1)
        .expect("pass the native probe binary");
    let name = "Settings.recorded";
    let result = Command::new(&binary)
        .arg("settings-slot-test")
        .output()
        .expect("run slot check");
    assert_eq!(result.status.code(), Some(86), "{result:?}");
    let reason = String::from_utf8(result.stderr).unwrap();
    assert!(
        reason.starts_with(&format!("unserved {name}: record ")),
        "{reason}"
    );
    assert!(reason.contains(" exceeds slot "), "{reason}");
    print!("{reason}");
    let mut trace = String::new();
    std::io::stdin().read_to_string(&mut trace).unwrap();
    settled(&trace).unwrap();
    for call in [
        "xp_reader_view",
        "xp_app_loop",
        "xp_app_render",
        "xp_hal_power_unlock",
    ] {
        let changed = trace.replacen(call, &format!("X{}", &call[1..]), 1);
        assert!(settled(&changed).is_err(), "accepted changed {call}");
    }
    let changed = trace.replacen(
        "loop begin\ncall xp_app_loop",
        "loop begin\ncall Xp_app_loop",
        1,
    );
    assert!(settled(&changed).is_err(), "accepted changed loop task");
    println!("Home order matched including 199 loop turns. Changed calls rejected.");
}

#[test]
fn reordered_missing_and_extra_calls_fail() {
    let edges = "1\t1\tlock\n2\t1\tunlock";
    assert!(verify("call lock\ncall unlock", edges).is_ok());
    assert!(verify("call unlock\ncall lock", edges).is_err());
    assert!(verify("call lock", edges).is_err());
    assert!(verify("call lock\ncall unlock\ncall lock", edges).is_err());
}

#[test]
fn repeated_callbacks_are_counted() {
    let edges = "2361\t2\twrite";
    assert!(verify("call write\ncall write", edges).is_ok());
    assert!(verify("call write", edges).is_err());
}
