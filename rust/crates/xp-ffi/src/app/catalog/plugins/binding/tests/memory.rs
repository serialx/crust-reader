#![forbid(unsafe_code)]
//! Allocation faults in the plugin catalog steps (OOM1). Each flow is run
//! once per allocation it makes, with that allocation denied, in its own
//! process. Every fault must end the flow with the memory error that the
//! screen shows (STR_MEMORY_ERROR), or abort in an infallible allocation as
//! the native catalog aborts. No fault may become another result such as
//! "not signed in", a feed, sign-in or download error, a missing row, an
//! unsaved token or a book outside its folder.
//!
//! The flows call the binding the way `screen.rs` does: a step that ran out
//! of memory is shown by `show` (take_memory) or `run` (settle). The test
//! double makes the allocations the device HAL makes for each step
//! (`device_copy`); its own bookkeeping is not counted (`quiet`).
use super::*;
use crate::app::home_test_allocator::{arm, disarm};
use std::process::Command;

const KEY: &str = "XP_PLUGIN_MEMORY_FAULT";
const FLOWS: [&str; 5] = ["browse", "sign-in", "download", "password", "bundle"];
const MEMORY: &str = "memory";

fn card(flow: &str) -> Binding<'static, Card> {
    let manifest: &[u8] = match flow {
        // device.rs:122: the token read that became "not signed in".
        "browse" => br#"{"token":{"file":"token"},"auth":{"type":"password","request":{"url":"grant"}},"browse":{"url":"feed/{token}","items":"rows","fields":{"id":"id"}}}"#,
        // credentials.rs:155: the token save after a device sign-in.
        "sign-in" => br#"{"browse":{"url":"feed","lists":[{"title":"fixed"}]},"token":{"file":"token","path":"saved.key"},"auth":{"request":{"url":"begin"},"poll":{"url":"poll"}}}"#,
        // OOM2, drain.rs: the token document of a password sign-in.
        "password" => br#"{"token":{"file":"token"},"auth":{"type":"password","request":{"url":"grant"}},"browse":{"url":"feed/{token}","items":"rows","fields":{"id":"id"}}}"#,
        // OOM2, install.rs finish_bundle: the staged moves, then the event
        // table, whose escaped names and meta key are decoded copies.
        "bundle" => br#"{"events":{"reader\u002eopen":{"require_meta":"k\u0065y"}},"browse":{"url":"feed","items":"rows","fields":{"id":"id"}},"download":{"dest_dir":"/apps","bundle":{"base":"base","files":"files"}}}"#,
        // install.rs: the destination checks, the transfer and the sidecar.
        _ => br#"{"browse":{"url":"feed","items":"rows","fields":{"id":"id"}},"download":{"url":"https://example.invalid/{id}","filename":"{title}.epub","dest_dir":"/Books","sidecar":{"path":"{dest}.meta.json","body":"{id}"}}}"#,
    };
    let mut io = Card {
        lenient: true,
        ..Card::default()
    };
    io.put(b"/plugins/a", b"d");
    io.put(b"/plugins/a/device.json", manifest);
    match flow {
        "browse" => {
            io.put(b"/plugins/a/token", br#"{"token":"t1"}"#);
            io.replies.push_back(Reply {
                status: 200,
                data: br#"{"rows":[{"title":"A","id":"a1"},{"title":"B","id":"b2"}]}"#.to_vec(),
                // A token lost to a fault must not be sent as an empty one.
                check: |r, _, _| r.url == b"feed/t1",
            });
        }
        "sign-in" => {
            io.reply(200, br#"{"user_code":"a","device_code":"b"}"#);
            io.reply(200, br#"{"access_token":"new"}"#);
        }
        "password" => {
            io.put(b"/plugins/a/token", br#"{"token":"t0"}"#);
            io.replies.push_back(Reply {
                status: 401,
                data: Vec::new(),
                check: |r, _, _| r.url == b"feed/t0",
            });
            io.replies.push_back(Reply {
                status: 200,
                data: br#"{"access_token":"new"}"#.to_vec(),
                check: |r, _, _| r.url == b"grant",
            });
            io.replies.push_back(Reply {
                status: 200,
                data: br#"{"rows":[{"title":"A","id":"a1"}]}"#.to_vec(),
                // Only a saved and adopted token is sent.
                check: |r, _, _| r.url == b"feed/new",
            });
        }
        "bundle" => {
            io.put(b"/apps", b"d");
            io.reply(
                200,
                br#"{"rows":[{"title":"A","id":"p1","base":"https://example.invalid/b","files":["x.js","y.js"]}]}"#,
            );
        }
        _ => io.reply(200, br#"{"rows":[{"title":"A","id":"a1"}]}"#),
    }
    Binding::new(io, identity())
}

/// The result text, built without counting its allocations.
fn other(text: std::fmt::Arguments) -> String {
    let _quiet = quiet();
    text.to_string()
}
fn memory() -> String {
    let _quiet = quiet();
    MEMORY.to_string()
}

/// Screen::run: the memory error, or the action that ends the flow.
fn settle(h: &mut Binding<'static, Card>, action: Action) -> String {
    match h.settle(action) {
        Action::Memory => memory(),
        action => other(format_args!("{action:?}")),
    }
}

/// enterPluginPicker, enterCatalog and startBrowse as the screen runs them.
fn open(h: &mut Binding<'static, Card>, v: &mut Plugins, s: &mut State) -> Result<Action, String> {
    v.picker(s, h);
    if h.take_memory() {
        return Err(memory());
    }
    let action = v.pick(h, 1);
    if action != Action::Catalog(0) {
        return Err(settle(h, action));
    }
    let action = v.enter(s, h, 0);
    if h.take_memory() {
        return Err(memory());
    }
    if action != Action::CheckWifi {
        return Err(settle(h, action));
    }
    let action = v.start(s, h, Binding::index);
    if h.take_memory() {
        return Err(memory());
    }
    Ok(action)
}

/// fetchPage: the rows, or what the screen shows instead.
fn fetch(h: &mut Binding<'static, Card>, v: &mut Plugins, s: &mut State) -> Result<(), String> {
    match h.fetch(v, s) {
        Ok(()) if h.take_memory() => Err(memory()),
        Ok(()) => Ok(()),
        Err(Action::Parse) if h.take_memory() => Err(memory()),
        Err(action) => Err(settle(h, action)),
    }
}

fn flow(name: &str, h: &mut Binding<'static, Card>) -> String {
    let mut v = Plugins::default();
    let mut s = State::new(PLUGINS, -1, 0);
    let start = match open(h, &mut v, &mut s) {
        Ok(action) => action,
        Err(shown) => return shown,
    };
    match name {
        "browse" => {
            if start != Action::Fetch(1) {
                return settle(h, start);
            }
            if let Err(shown) = fetch(h, &mut v, &mut s) {
                return shown;
            }
            // The result text is test bookkeeping; its copies are not counted.
            let _quiet = quiet();
            let ids = (0..h.item_count())
                .map(|i| h.item_id(i))
                .collect::<Vec<_>>()
                .concat();
            format!("rows {}", String::from_utf8_lossy(&ids))
        }
        "password" => {
            if start != Action::Fetch(1) {
                return settle(h, start);
            }
            if let Err(shown) = fetch(h, &mut v, &mut s) {
                return shown;
            }
            let _quiet = quiet();
            let ids = (0..h.item_count())
                .map(|i| h.item_id(i))
                .collect::<Vec<_>>()
                .concat();
            let saved = h.io.fs.get(&b"/plugins/a/token"[..]).map(Vec::as_slice)
                == Some(&br#"{"token":"new"}"#[..]);
            format!("rows {} saved={saved}", String::from_utf8_lossy(&ids))
        }
        "bundle" => {
            if start != Action::Fetch(1) {
                return settle(h, start);
            }
            if let Err(shown) = fetch(h, &mut v, &mut s) {
                return shown;
            }
            s.set_mode(xp_ui::catalog::state::DOWNLOADING);
            let result = h.download_row(&v, &mut s, 0);
            let shown = if h.take_memory() {
                memory()
            } else {
                let events = h.entries.iter().map(|e| e.events).sum::<u8>();
                other(format_args!("{result:?} events={events}"))
            };
            // Both files are moved, or neither (no partial bundle).
            let _quiet = quiet();
            let moved = [&b"/apps/p1/x.js"[..], b"/apps/p1/y.js"]
                .iter()
                .filter(|k| h.io.fs.contains_key(**k))
                .count();
            if moved == 1 {
                shown + " partial"
            } else {
                shown
            }
        }
        "sign-in" => {
            if start != Action::Authenticate {
                return settle(h, start);
            }
            // beginAuth, then one pollAuth.
            let mut challenge = match h.begin_login(&mut s, || 1) {
                Ok(_) if h.take_memory() => return memory(),
                Ok(c) => c,
                Err(f) => return auth_failed(h, f),
            };
            let result = h.poll_login(&mut v, &mut s, &mut challenge, || 5001);
            match result {
                Ok(_) if h.take_memory() => memory(),
                Ok(action) => {
                    let saved =
                        h.io.fs
                            .get(&b"/plugins/a/token"[..])
                            .is_some_and(|t| t.windows(3).any(|w| w == b"new"));
                    other(format_args!("{action:?} saved={saved}"))
                }
                Err(f) => auth_failed(h, f),
            }
        }
        _ => {
            if start != Action::Fetch(1) {
                return settle(h, start);
            }
            if let Err(shown) = fetch(h, &mut v, &mut s) {
                return shown;
            }
            s.set_mode(xp_ui::catalog::state::DOWNLOADING);
            let result = h.download_row(&v, &mut s, 0);
            // end_download shows the rows first; that show takes the note.
            let shown = if h.take_memory() {
                memory()
            } else {
                let sidecar = h.io.fs.contains_key(&b"/Books/A.epub.meta.json"[..]);
                let book = h.io.fs.contains_key(&b"/Books/A.epub"[..]);
                other(format_args!("{result:?} book={book} sidecar={sidecar}"))
            };
            // A destination check that failed must not move the book.
            let _quiet = quiet();
            let stray =
                h.io.fs
                    .keys()
                    .any(|k| k.ends_with(b".epub") && !k.starts_with(b"/Books/"));
            if stray {
                shown + " stray"
            } else {
                shown
            }
        }
    }
}

/// Screen::auth_failed.
fn auth_failed(h: &mut Binding<'static, Card>, failure: AuthFailure) -> String {
    if h.take_memory() || failure == AuthFailure::Allocation {
        memory()
    } else {
        other(format_args!("{failure:?}"))
    }
}

/// One run in this process: `count` (no fault) or the index of the denied
/// allocation.
fn child(spec: &str) {
    let (name, at) = spec.split_once(':').unwrap();
    let mut h = card(name);
    let count = at == "count";
    const NEVER: usize = usize::MAX / 2;
    arm(if count { NEVER } else { at.parse().unwrap() });
    let shown = flow(name, &mut h);
    let (left, fired) = disarm();
    if count {
        println!("\nCOUNT {} {shown}", NEVER - left);
    } else {
        println!("\nOUTCOME {shown} fired={fired}");
    }
}

fn spawn(spec: &str) -> std::process::Output {
    let test = concat!(module_path!(), "::sweep");
    let test = &test[test.find("::").unwrap() + 2..];
    Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact", "--nocapture", "--test-threads=1"])
        .env(KEY, spec)
        .output()
        .unwrap()
}

#[test]
fn sweep() {
    if let Ok(spec) = std::env::var(KEY) {
        return child(&spec);
    }
    let expected = [
        "rows a1b2",
        "List(0) saved=true",
        "Ok(()) book=true sidecar=true",
        "rows a1 saved=true",
        "Ok(()) events=1",
    ];
    let mut failures = Vec::new();
    for (name, expected) in FLOWS.into_iter().zip(expected) {
        let out = spawn(&format!("{name}:count"));
        let text = String::from_utf8_lossy(&out.stdout);
        let line = text
            .lines()
            .find_map(|l| Some(&l[l.find("COUNT ")? + 6..]))
            .unwrap();
        let (count, shown) = line.split_once(' ').unwrap();
        assert_eq!(shown, expected, "{name} without a fault");
        let count: usize = count.parse().unwrap();
        let (mut shown_memory, mut aborted) = (0, 0);
        for at in 0..count {
            let out = spawn(&format!("{name}:{at}"));
            let text = String::from_utf8_lossy(&out.stdout);
            let line = text
                .lines()
                .find_map(|l| Some(&l[l.find("OUTCOME ")? + 8..]));
            let infallible = String::from_utf8_lossy(&out.stderr).contains("memory allocation of");
            match line {
                Some(l) if out.status.success() && l == "memory fired=true" => shown_memory += 1,
                None if infallible && !out.status.success() => aborted += 1,
                _ => failures.push(format!(
                    "{name} fault {at}: {:?} {}",
                    line,
                    String::from_utf8_lossy(&out.stderr)
                        .lines()
                        .find(|l| l.contains("panicked") || l.contains("assert"))
                        .unwrap_or("")
                )),
            }
        }
        println!("{name}: {count} faults, {shown_memory} memory error, {aborted} infallible abort");
        assert!(shown_memory > 0, "{name}: no fault reached a fallible step");
    }
    assert!(
        failures.is_empty(),
        "absorbed faults:\n{}",
        failures.join("\n")
    );
}

/// plugins.rs search and directory history, view.rs directory row, and the
/// uninstall copies (picker.rs) each make one allocation.
#[test]
fn single_steps_show_the_memory_error() {
    let mut s = State::new(PLUGINS, -1, 0);
    let mut v = Plugins::default();
    arm(0);
    let action = v.search(&mut s, b"query");
    assert_eq!(disarm(), (0, true));
    assert_eq!(action, Action::Memory);

    let path = Text::copy(b"/dir").unwrap();
    arm(0);
    let action = v.directory(&s, path);
    assert_eq!(disarm(), (0, true));
    assert_eq!(action, Action::Memory);

    let mut io = Card::default();
    io.put(b"/plugins/a", b"d");
    io.put(b"/plugins/a/device.json", br#"{"browse":{"url":"feed"}}"#);
    let mut h = Binding::new(io, identity());
    s = State::new(PLUGINS, -1, 0);
    v.picker(&mut s, &mut h);
    assert!(h.removal(&v, &s, 1).is_some());
    arm(0);
    let removal = h.removal(&v, &s, 1);
    assert_eq!(disarm(), (0, true));
    assert!(removal.is_none());
    // uninstall: run(Stay) shows the memory error.
    assert_eq!(h.settle(Action::Stay), Action::Memory);
    assert_eq!(h.settle(Action::Stay), Action::Stay);
}

#[test]
fn session_denial_and_details_lookup_do_not_become_empty_results() {
    for reuse in [true, false] {
        let mut h = card("browse");
        arm(0);
        h.open_session(reuse);
        assert_eq!(disarm(), (0, true));
        assert!(h.io.session.is_none());
        assert_eq!(h.settle(Action::Stay), Action::Memory);
        assert_eq!(h.settle(Action::Stay), Action::Stay);
    }
    let mut host = card("browse");
    let mut visit = Plugins::default();
    let mut state = State::new(PLUGINS, -1, 0);
    assert_eq!(
        open(&mut host, &mut visit, &mut state).unwrap(),
        Action::Fetch(1)
    );
    fetch(&mut host, &mut visit, &mut state).unwrap();
    arm(0);
    let _ = host.details(0);
    assert_eq!(disarm(), (0, true));
    assert_eq!(host.settle(Action::Error), Action::Memory);
    assert!(host.details(0).is_some());
    assert!(!host.take_memory());
}
