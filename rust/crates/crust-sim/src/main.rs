//! Verify the trace of one continuous cold boot. Each case owns its process.
//! The native driver schedules one loop, then a pending render, on one thread. It cannot
//! reproduce preemption. The X3 entered the loop 14 times during the first Home transfer.
//! Boot stops on entry to the first viewport request, before that transfer.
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
    let mut trace = String::new();
    std::io::stdin().read_to_string(&mut trace).unwrap();
    assert!(trace.ends_with("stop xp_reader_view\n"));
    verify(&trace, include_str!("../x3-o0-d0-boot/way.tsv")).unwrap();
    print!("{trace}");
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
