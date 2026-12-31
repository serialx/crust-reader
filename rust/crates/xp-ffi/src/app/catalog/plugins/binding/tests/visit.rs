#![forbid(unsafe_code)]
use super::super::super::{hub_step, install, HubStep, README_LIMIT};
use super::*;
use view::Label::{Events, Key, Literal, Version};
use xp_core::i18n::ids::*;
use xp_ui::{
    catalog::{
        driver,
        network::{self, Command, Event},
        state::*,
    },
    model::{Input, BACK, CONFIRM, NAV_NEXT},
    runtime::SceneGate,
};

fn picker() -> (Binding<'static, Card>, Plugins, State) {
    let mut io = Card::default();
    for name in ["a", "b", "c"] {
        io.put(format!("/plugins/{name}").as_bytes(), b"d");
        io.put(
            format!("/plugins/{name}/device.json").as_bytes(),
            br#"{"browse":{"url":"feed"}}"#,
        );
    }
    let mut host = Binding::new(io, identity());
    let mut visit = Plugins::default();
    let mut s = State::new(PLUGINS, -1, 0);
    visit.picker(&mut s, &mut host);
    (host, visit, s)
}

fn frame(s: &mut State, pressed: u32, released: u32) -> driver::Delivery {
    driver::update(
        s,
        &SceneGate::default(),
        None,
        driver::Event::Frame(Input {
            pressed,
            released,
            ..Input::default()
        }),
        driver::Facts {
            count: 4,
            ..Default::default()
        },
    )
}

#[test]
fn picker_restores_the_folder_after_sort_prompt_changes_and_failed_load() {
    let (mut host, mut visit, mut s) = picker();
    assert_eq!(host.heading(&visit, &s), (Key(STR_PLUGINS), None));
    assert_eq!(host.count(&visit, &s), 4);
    assert_eq!(host.row(&visit, &s, 0).unwrap().label, Key(STR_PLUGIN_HUB));
    assert_eq!(host.row(&visit, &s, 2).unwrap().value, Some(Literal(b">")));
    assert_eq!(host.activate(&mut visit, &mut s, 2), Action::Catalog(1));
    host.io.put(b"/plugins/b/device.json", b"invalid");
    assert_eq!(visit.enter(&mut s, &mut host, 1), Action::Error);
    assert_eq!(host.heading(&visit, &s), (Literal(b"b"), None));
    host.io.put(
        b"/plugins/b/device.json",
        br#"{"title":"Z","events":{"reader.open":{}},"description":"Info"}"#,
    );
    visit.picker(&mut s, &mut host);
    assert_eq!(s.list.selected, 3);
    assert_eq!(
        host.row(&visit, &s, 3).unwrap().subtitle,
        Some(Events(1, b"Info"))
    );
    assert_eq!(host.activate(&mut visit, &mut s, 0), Action::HubMenu);
    assert_eq!(s.popup, 1);
    assert!(host.footer(&visit, &s).is_none());
    assert_eq!(host.activate(&mut visit, &mut s, 1), Action::Stay);
    assert!(frame(&mut s, NAV_NEXT, 0).invalidate);
    let option = frame(&mut s, 0, CONFIRM);
    assert_eq!(option.action, driver::Action::HubOption);
    assert_eq!(visit.hub_option(&mut host, option.value), Action::Picker);
    visit.picker(&mut s, &mut host);
    assert!(host.io.hidden && host.io.closed);
    assert_eq!(s.list.selected, 2);
    assert_eq!(host.count(&visit, &s), 3);
    assert_eq!(host.row(&visit, &s, 2).unwrap().label, Literal(b"Z"));
    assert_eq!(host.io.requests, 0);
}

#[test]
fn list_and_search_titles_use_the_displayed_page_only_while_browsing() {
    let (host, mut visit, mut s) =
        setup(br#"{"browse":{"url":"feed","lists":[{"title":"Books"},{"title":"Series"}]}}"#);
    s.set_mode(LIST_PICKER);
    assert_eq!(host.count(&visit, &s), 2);
    assert_eq!(host.row(&visit, &s, 1).unwrap().label, Literal(b"Series"));
    assert_eq!(host.activate(&mut visit, &mut s, 1), Action::List(1));
    assert_eq!(host.heading(&visit, &s), (Literal(b"a"), None));
    s.current_list = 1;
    s.set_mode(BROWSING);
    assert_eq!(host.heading(&visit, &s), (Literal(b"Series"), None));
    s.page = 2;
    assert_eq!(host.heading(&visit, &s), (Literal(b"Series"), Some(2)));
    assert_eq!(visit.search(&mut s, b"book"), Action::Fetch(1));
    s.page = 3;
    assert_eq!(
        host.heading(&visit, &s),
        (view::Label::Search(b"book"), Some(3))
    );
    s.set_mode(DOWNLOADING);
    assert_eq!(host.heading(&visit, &s), (Literal(b"a"), None));
    assert_eq!(
        host.footer(&visit, &s).unwrap(),
        [Some(STR_CANCEL), None, None, None]
    );
    assert_eq!(host.count(&visit, &s), 0);
}

#[test]
fn confirmation_cannot_delete_a_different_plugin_or_the_hub_prompt() {
    let (mut host, mut visit, mut s) = picker();
    for row in [-1, 0, 4] {
        assert!(host.removal(&visit, &s, row).is_none());
    }
    s.popup = 1;
    assert!(host.removal(&visit, &s, 1).is_none());
    s.popup = 0;
    host.entries[0].dir = b"/plugins/b".to_vec();
    assert!(host.removal(&visit, &s, 1).is_none());
    host.io.ops.clear();
    let removal = host.removal(&visit, &s, 2).unwrap();
    host.finish_removal(&mut visit, &mut s, removal, true);
    assert!(host.io.ops.is_empty());
    let removal = host.removal(&visit, &s, 2).unwrap();
    host.entries.swap(1, 2);
    host.finish_removal(&mut visit, &mut s, removal, false);
    assert_eq!(host.io.ops, "rx");
    assert!(!host.io.exists(b"/plugins/b") && host.io.exists(b"/plugins/c"));
    assert_eq!(s.list.selected, 2);
    assert_eq!(host.row(&visit, &s, 2).unwrap().label, Literal(b"c"));
    for (row, selected) in [(2, 1), (1, 0)] {
        let removal = host.removal(&visit, &s, row).unwrap();
        host.finish_removal(&mut visit, &mut s, removal, false);
        assert_eq!(s.list.selected, selected);
    }
    assert!(host.entries.is_empty());
}

#[test]
fn failed_removal_rescans_but_only_success_retargets_the_cursor() {
    for (deny, ops, selected) in [(1, "rx", 1), (2, "rrx", 3), (0, "rrx", 3)] {
        let (mut host, mut visit, mut s) = picker();
        host.return_name = b"a".to_vec();
        let dir = host.marker_dir(b"/plugins/b").unwrap();
        host.io.put(&dir, b"d");
        host.io.ops.clear();
        host.io.deny = [deny, 0];
        let removal = host.removal(&visit, &s, 2).unwrap();
        // The next folder changes position before discovery runs again.
        host.io.put(b"/plugins/d", b"d");
        host.io
            .put(b"/plugins/d/manifest.json", br#"{"title":"bb"}"#);
        host.finish_removal(&mut visit, &mut s, removal, false);
        assert_eq!(host.io.ops, ops);
        assert_eq!(host.io.exists(&dir), deny != 0);
        assert_eq!(s.list.selected, selected);
        assert_eq!(host.io.requests, 0);
    }
}

#[test]
fn readme_borrows_the_title_and_rejects_empty_missing_or_oversized_text() {
    let (mut host, mut visit, mut s) = picker();
    host.io.fs.remove(b"/plugins/a/device.json".as_slice());
    host.io.put(b"/plugins/a/plugin.js", b"");
    let path = b"/plugins/a/README.md";
    host.io.put(path, b"");
    visit.picker(&mut s, &mut host);
    assert_eq!(
        host.row(&visit, &s, 1).unwrap().subtitle,
        Some(Key(STR_PLUGIN_WEB_ONLY))
    );
    assert_eq!(host.activate(&mut visit, &mut s, 1), Action::Readme(0));
    for size in [0, 1, README_LIMIT, README_LIMIT + 1] {
        let body = vec![b'x'; size];
        host.io.put(path, &body);
        let expected = (1..=README_LIMIT).contains(&size);
        let mut pushed = false;
        assert_eq!(
            visit.readme(&mut host, 0, |title, text| {
                assert_eq!(title, b"a");
                assert_eq!(text.bytes(), body);
                pushed = true;
                true
            }),
            expected
        );
        assert_eq!(pushed, expected);
    }
    host.io.fs.remove(path.as_slice());
    assert!(!visit.readme(&mut host, 0, |_, _| unreachable!()));
    assert!(host.io.session.is_none() && host.io.events == 0);
}

#[test]
fn readme_checks_the_heap_floor_and_closes_before_child_delivery() {
    let (mut host, mut visit, mut s) = picker();
    let path = b"/plugins/a/README.md";
    host.io.put(path, b"d");
    visit.picker(&mut s, &mut host);
    let trace = host.io.trace.clone();
    assert!(!visit.readme(&mut host, 0, |_, _| unreachable!()));
    assert_eq!(*trace.reads.borrow(), [0, 1]);
    host.io.put(path, b"setup");
    for (largest, short, fail, push) in [
        (516, false, None, false),
        (517, true, None, false),
        (517, false, Some(0), false),
        (517, false, None, true),
    ] {
        trace.reads.borrow_mut().clear();
        host.io.largest = Some(largest);
        host.io.short = short;
        host.io.fail = fail;
        let mut delivered = false;
        assert!(!visit.readme(&mut host, 0, |_, text| {
            assert_eq!(*trace.reads.borrow(), [0, 5, 1]);
            assert_eq!(text.bytes(), b"setup");
            delivered = true;
            false
        }));
        assert_eq!(delivered, push);
        assert_eq!(
            trace.reads.borrow().as_slice(),
            if largest < 517 {
                &[0, 1][..]
            } else {
                &[0, 5, 1][..]
            }
        );
    }
}

#[test]
fn pager_rows_share_the_painted_counts_and_never_open_details() {
    let (mut host, mut visit, mut s) = setup(br#"{"browse":{"url":"feed","items":"rows","fields":{"version":"v","id":"id"},"search":{"url":"find"},"page_size":1}}"#);
    host.io.put(
        RESPONSE,
        br#"{"rows":[{"title":"a"},{"title":"b","v":"1.2.3","id":"b"},{"title":"c"}]}"#,
    );
    host.vars.nav.page = 2;
    s.page = 2;
    s.set_mode(BROWSING);
    assert!(host.reparse_response());
    host.publish_more(&mut s);
    assert_eq!(host.count(&visit, &s), 3);
    assert_eq!(host.row(&visit, &s, 0).unwrap().label, Key(STR_PREV_PAGE));
    assert_eq!(
        host.row(&visit, &s, 1).unwrap().value,
        Some(Version(b"1.2.3"))
    );
    assert_eq!(host.row(&visit, &s, 2).unwrap().label, Key(STR_NEXT_PAGE));
    assert!(host.row(&visit, &s, 3).is_none());
    assert_eq!(
        host.footer(&visit, &s).unwrap(),
        [
            Some(STR_BACK),
            Some(STR_FETCH),
            Some(STR_SEARCH),
            Some(STR_DIR_DOWN)
        ]
    );
    s.select(1, false);
    assert_eq!(host.footer(&visit, &s).unwrap()[1], Some(STR_DETAILS));
    for (row, expected) in [
        (-1, Action::Stay),
        (3, Action::Stay),
        (1, Action::Details(0)),
        (0, Action::Fetch(1)),
        (2, Action::Fetch(3)),
    ] {
        s.page = 2;
        assert_eq!(host.activate(&mut visit, &mut s, row), expected);
    }
    assert_eq!(host.io.requests, 0);
}

#[test]
fn hub_uses_shared_completion_and_only_wifi_cancel_swallows_held_back() {
    let (mut host, mut visit, mut s) = picker();
    assert_eq!(host.activate(&mut visit, &mut s, 0), Action::HubMenu);
    let option = frame(&mut s, 0, CONFIRM);
    assert_eq!(
        visit.hub_option(&mut host, option.value),
        Action::InstallHub
    );
    let mut child = State::new(HUB, -1, 0);
    child.set_mode(CHECK_WIFI);
    for (cancelled, held) in [(true, true), (true, false), (false, true), (false, false)] {
        if cancelled {
            let cmd = network::next(None, Event::WifiResult { cancelled });
            assert_eq!(hub_step(&mut child, cmd), HubStep::DisconnectAndCancel);
        }
        visit.hub_return(&mut s, cancelled, held);
        visit.picker(&mut s, &mut host);
        assert_eq!(
            frame(&mut s, 0, BACK).action,
            if cancelled && held {
                driver::Action::None
            } else {
                driver::Action::Back
            }
        );
        assert_eq!(frame(&mut s, 0, BACK).action, driver::Action::Back);
    }
    for (result, home, expected) in [
        (3, false, HubStep::Finish),
        (3, true, HubStep::Home),
        (1, false, HubStep::Error(STR_DOWNLOAD_FAILED)),
        (5, false, HubStep::Error(STR_FETCH_FEED_FAILED)),
        (0, false, HubStep::Redraw),
    ] {
        assert_eq!(
            hub_step(&mut child, Command::Browse),
            HubStep::PaintBeforeInstall
        );
        assert_eq!(child.mode, DOWNLOADING);
        if result == 0 {
            install(&mut host).unwrap();
        }
        let cmd = network::next(None, Event::Finish { result, home });
        assert_eq!(hub_step(&mut child, cmd), expected);
    }
    assert_eq!(child.mode, DONE);
    assert_eq!(
        frame(&mut child, 0, CONFIRM).action,
        driver::Action::Complete
    );
    visit.picker(&mut s, &mut host);
    assert_eq!(host.entries[0].name, b"pluginhub");
    assert_eq!(host.io.files, 4);
}
