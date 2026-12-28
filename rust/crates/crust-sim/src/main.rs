//! Runs each probe in a fresh process because the firmware owns static application state.
//! The native driver schedules one loop, then a pending render, on one thread. It cannot
//! reproduce preemption. The X3 entered the loop 14 times during the first Home transfer.
//! These two independent probes end before that transfer.
#![forbid(unsafe_code)]

use std::{path::Path, process::Command};

fn verify(trace: &str, interval: &str) -> Result<(), String> {
    let mut actual = trace.lines().filter_map(|line| {
        line.strip_prefix("call ")
            .or_else(|| line.strip_prefix("stop "))
    });
    // app_init is a prerequisite of the isolated Boot probe. Font registration and
    // discovery separate it from the measured Boot interval on the device.
    if interval.starts_with("4640\t") {
        for name in [
            "xp_app_init",
            "model.lock",
            "model.unlock",
            "heap_caps_malloc",
            "model.lock",
            "model.unlock",
        ] {
            if actual.next() != Some(name) {
                return Err(format!("Boot probe initialization expected {name}"));
            }
        }
    }
    for edge in interval.lines() {
        let name = edge.rsplit_once('\t').unwrap().1;
        let observed = actual.next();
        if observed != Some(name) {
            return Err(format!("chip edge {edge}, observed {observed:?}"));
        }
    }
    if let Some(extra) = actual.next() {
        return Err(format!("unexpected boundary call {extra}"));
    }
    Ok(())
}

fn probe(binary: &Path, mode: &str, interval: &str) {
    let run = || {
        let output = Command::new(binary).arg(mode).output().expect("run probe");
        assert_eq!(output.status.code(), Some(86), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        String::from_utf8(output.stdout).expect("UTF-8 transcript")
    };
    let transcript = run();
    assert_eq!(transcript, run(), "non-repeatable {mode}");
    print!("{transcript}");
    let stop = interval.split_whitespace().last().unwrap();
    assert!(transcript.ends_with(&format!("stop {stop}\n")));
    verify(&transcript, interval).unwrap();
}

fn main() {
    let binary = std::env::args_os()
        .nth(1)
        .expect("pass the native probe binary");
    for (mode, name) in [
        ("home-slot-test", "Home.receipt"),
        ("settings-slot-test", "Settings.recorded"),
    ] {
        let result = Command::new(&binary)
            .arg(mode)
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
    }
    probe(
        Path::new(&binary),
        "setup-probe",
        include_str!("../setup.tsv"),
    );
    probe(
        Path::new(&binary),
        "boot-probe",
        include_str!("../boot.tsv"),
    );
}

#[test]
fn reordered_missing_and_extra_calls_fail() {
    let edges = "1\tA\tlock\n2\tA\tunlock";
    assert!(verify("call lock\ncall unlock", edges).is_ok());
    assert!(verify("call unlock\ncall lock", edges).is_err());
    assert!(verify("call lock", edges).is_err());
    assert!(verify("call lock\ncall unlock\ncall lock", edges).is_err());
}
