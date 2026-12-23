use super::*;
use crate::app::{dialog_tests, keyboard_tests, ActivityResult, App, Owner, Session, Target};
use crate::settings::opds::{Codec, File, Store, Vector};
use editor::{Editor, Effect};
use std::{cell::RefCell, rc::Rc};
use xp_ui::model::Input;

type Row = [Vec<u8>; 8];
#[derive(Default)]
struct Rows {
    data: Vec<Row>,
    scratch: Row,
    events: Vec<(u32, usize)>,
}
impl Vector for Rows {
    fn count(&self) -> usize {
        self.data.len()
    }
    fn field(&self, i: usize, f: usize) -> &[u8] {
        &self.data[i][f]
    }
    fn set(&mut self, i: usize, f: usize, s: &[u8]) {
        let row = if i == usize::MAX {
            &mut self.scratch
        } else {
            &mut self.data[i]
        };
        row[f] = s.to_vec();
    }
    fn clear(&mut self) {
        self.data.clear()
    }
    fn reserve(&mut self, n: usize) {
        assert!(n <= 8);
        self.data.reserve(n)
    }
    fn reset(&mut self) {
        self.scratch = Row::default()
    }
    fn append(&mut self) {
        self.data.push(core::mem::take(&mut self.scratch))
    }
    fn erase(&mut self, i: usize) {
        self.data.remove(i);
    }
    fn diagnostic(&mut self, e: u32, n: usize) {
        self.events.push((e, n))
    }
}

// Fixed answers for synthetic fields, including an encoding failure.
#[derive(Default)]
struct Codes {
    fail: bool,
    bytes: Vec<u8>,
}
impl Codec for Codes {
    fn key(&self) -> [u8; 6] {
        [1, 2, 3, 4, 5, 6]
    }
    fn encode(&mut self, s: &[u8]) -> Option<&[u8]> {
        if self.fail {
            return None;
        }
        self.bytes.clear();
        let key = self.key();
        let mut block = s.to_vec();
        unsafe {
            crate::settings::xp_store_xor(block.as_mut_ptr(), block.len(), key.as_ptr(), key.len())
        };
        self.bytes.extend_from_slice(match block.as_slice() {
            b"ugpp" => b"dWdwcA==",
            b"`8a" => b"YDhh",
            _ => return None,
        });
        Some(&self.bytes)
    }
    fn base64_decode(&mut self, s: &[u8]) -> Option<&mut [u8]> {
        self.bytes = match s {
            b"dWdwcA==" => b"ugpp".to_vec(),
            b"YDhh" => b"`8a".to_vec(),
            _ => return None,
        };
        Some(&mut self.bytes)
    }
}
#[derive(Default)]
struct Card {
    model_locked: std::rc::Rc<std::cell::Cell<bool>>,
    bytes: Vec<u8>,
    output: Vec<u8>,
    events: Vec<&'static str>,
    locked: bool,
    fail: &'static str,
}
impl File for Card {
    fn lock(&mut self, on: bool) {
        assert!(!self.model_locked.get());
        assert_ne!(on, self.locked);
        self.locked = on;
        self.events.push(if on { "lock" } else { "unlock" })
    }
    fn exists(&self) -> bool {
        assert!(self.locked);
        self.fail != "missing"
    }
    fn read(&mut self) -> &[u8] {
        self.events.push("read");
        &self.bytes
    }
    fn begin_output(&mut self) {
        assert!(self.locked);
        self.output.clear();
        self.events.push("begin")
    }
    fn append(&mut self, s: &[u8]) -> bool {
        self.output.extend_from_slice(s);
        self.fail != "append"
    }
    fn mkdir(&mut self) {
        self.events.push("mkdir")
    }
    fn write(&mut self) -> bool {
        self.events.push("write");
        if self.fail == "write" {
            return false;
        }
        self.bytes = self.output.clone();
        true
    }
    fn close(&mut self) {
        self.events.push("close")
    }
    fn failed_resave(&mut self) {
        assert!(!self.locked);
        self.events.push("resave failed")
    }
}
type Servers = Store<Rows, Codes, Card>;
fn servers(bytes: &[u8]) -> Servers {
    Store {
        vector: Rows::default(),
        codec: Codes::default(),
        file: Card {
            bytes: bytes.to_vec(),
            ..Card::default()
        },
    }
}

#[test]
fn legacy_load_unlocks_before_resave_and_preserves_each_failure() {
    let input=br#"{"servers":[{"name":"A","url":"u","username":"n","password":"test","headers":[{"name":"X","value_obf":"YDhh"}]}]}"#;
    let expected=br#"{"servers":[{"name":"A","url":"u","username":"n","password_obf":"dWdwcA==","headers":[{"name":"X","value_obf":"YDhh"},{"name":"","value_obf":""}]}]}"#;
    for failure in ["", "encode", "append", "write"] {
        let mut store = servers(input);
        store.file.fail = failure;
        store.codec.fail = failure == "encode";
        assert!(store.reload());
        assert_eq!(store.vector.events, [(7, 1), (8, 0)]);
        assert_eq!(store.vector.field(0, 3), b"test");
        assert_eq!(store.vector.field(0, 5), b"a:b");
        let mut events = vec!["lock", "read", "close", "unlock", "lock", "begin", "mkdir"];
        if matches!(failure, "" | "write") {
            events.push("write")
        }
        events.extend(["close", "unlock"]);
        if !failure.is_empty() {
            events.push("resave failed")
        }
        assert_eq!(store.file.events, events);
        if failure.is_empty() {
            assert_eq!(store.file.bytes, expected);
            store.file.events.clear();
            assert!(store.reload());
            assert_eq!(store.file.events, ["lock", "read", "close", "unlock"]);
        } else {
            assert_eq!(store.file.bytes, input)
        }
    }
}

#[test]
fn edits_promote_only_after_write_and_failed_deletion_still_erases() {
    let mut store = servers(b"");
    let mut s = State::new(EDITOR, 8, 0);
    let mut e = Editor::enter(&mut s, &store.vector).unwrap();
    assert_eq!(s.server_index, -1);
    assert_eq!(e.prefill(1, false).unwrap().bytes(), b"https://");
    store.file.fail = "write";
    assert_eq!(e.edit(&mut s, &mut store, 0, b"one"), Effect::SaveError);
    assert_eq!(
        (s.new_server, s.save_error, store.vector.count()),
        (1, 1, 1)
    );
    assert_eq!(e.delete(&mut s, &mut store), Effect::Stay);
    store.file.fail = "";
    assert_eq!(e.edit(&mut s, &mut store, 1, b"http://"), Effect::Redraw);
    assert_eq!((s.server_index, s.new_server, s.save_error), (1, 0, 0));
    assert_eq!(store.vector.field(1, 1), b"");
    for (i, value) in [
        (0, &b""[..]),
        (1, b"u"),
        (2, b"name"),
        (3, b"test"),
        (4, b" X : a:b\t"),
        (5, b" Y "),
    ] {
        assert_eq!(e.edit(&mut s, &mut store, i, value), Effect::Redraw);
    }
    assert_eq!(editor::label(&store.vector, 1), Some((&b"u"[..], None)));
    assert_eq!(e.prefill(3, true).unwrap().bytes(), b"******");
    assert_eq!(e.prefill(4, true).unwrap().bytes(), b"X: ******");
    assert_eq!(e.prefill(4, false).unwrap().bytes(), b"X: a:b");
    assert_eq!(e.prefill(5, false).unwrap().bytes(), b"Y");
    store.file.fail = "write";
    assert_eq!(e.edit(&mut s, &mut store, 0, b"two"), Effect::SaveError);
    assert_eq!(
        editor::label(&store.vector, 1),
        Some((&b"two"[..], Some(&b"u"[..])))
    );
    assert_eq!(e.delete(&mut s, &mut store), Effect::SaveError);
    assert_eq!(store.vector.count(), 1);
    let before = store.file.events.len();
    assert_eq!(e.delete(&mut s, &mut store), Effect::SaveError);
    assert_eq!(store.file.events.len(), before);
    store.file.fail = "";
    assert!(store.reload());
    assert_eq!(store.vector.count(), 2);
    assert_eq!(e.delete(&mut s, &mut store), Effect::Finish);
    assert!(store.reload());
    assert_eq!(store.vector.count(), 1);
}

#[test]
fn row_limit_reload_invalidation_and_folder_bytes() {
    let mut store =
        servers(format!(r#"{{"servers":[{}]}}"#, [r#"{"name":"row"}"#; 9].join(",")).as_bytes());
    assert!(store.reload());
    assert_eq!(store.vector.count(), 8);
    assert!(!store.put(None, [b""; 8]));
    let mut state = State::new(EDITOR, 3, 0);
    let editor = Editor::enter(&mut state, &store.vector).unwrap();
    store.file.bytes = br#"{"servers":[{"name":"short"}]}"#.to_vec();
    assert!(store.reload());
    assert_eq!(editor.prefill(0, false).unwrap().bytes(), b"row");
    for fail in ["missing", "empty", "invalid"] {
        store.file.fail = fail;
        store.file.bytes = if fail == "invalid" {
            vec![b'{']
        } else {
            vec![]
        };
        assert!(!store.reload());
        assert_eq!(store.vector.count(), 1);
    }
    for picker in [0, 1] {
        let mut model = Model::<u32>::new(State::new(SERVERS, -1, picker));
        model.state.select(3, true);
        editor::reload(&mut model, &mut store, SERVER_EDITOR_RETURN);
        assert_eq!(model.state.list.selected, 3 * picker as i32);
    }
    let mut out = [1; 64];
    editor::folder(b" \tbooks/// ", &mut out);
    assert_eq!(&out[..7], b"/books\0");
    editor::folder(b" /// ", &mut out);
    assert_eq!(out, [0; 64]);
    editor::folder(&[b'a'; 63], &mut out);
    assert_eq!((out[0], out[62], out[63]), (b'/', b'a', 0));
}

struct EditVisit {
    editor: Editor,
    state: State,
    store: Servers,
}
struct Shell(Rc<RefCell<EditVisit>>);
impl Session for Shell {
    fn facts(&self) -> abi::LegacyFacts {
        abi::LegacyFacts {
            kind: abi::OPDS_PICKER,
            ..unsafe { core::mem::zeroed() }
        }
    }
    fn enter(&self, _: &App) {}
    fn input(&self, app: &App, _: Input) {
        assert!(self.0.borrow_mut().editor.push(app, 0))
    }
    fn render(&self, _: &mut abi::RenderToken) -> bool {
        false
    }
    fn exit(&self) {}
    fn take_result(&self) -> ActivityResult {
        ActivityResult::Closed
    }
    fn failed_push(&self) {
        self.0.borrow_mut().editor.failed_push()
    }
    fn returned(&self, _: &App, result: ActivityResult) {
        assert!(!keyboard_tests::wifi_locked());
        let ActivityResult::Keyboard(result) = result else {
            panic!()
        };
        let mut visit = self.0.borrow_mut();
        let EditVisit {
            editor,
            state,
            store,
        } = &mut *visit;
        editor.returned(
            state,
            store,
            result.as_ref().and_then(keyboard::Result::text),
        );
    }
}
#[test]
fn app_keyboard_cancel_and_accept_return_to_same_editor() {
    let _serial = dialog_tests::APP_LOCK.lock().unwrap();
    let app = keyboard_tests::build_app();
    let mut store = servers(br#"{"servers":[{"name":"one"}]}"#);
    assert!(store.reload());
    let mut state = State::new(EDITOR, 0, 0);
    let editor = Editor::enter(&mut state, &store.vector).unwrap();
    let visit = Rc::new(RefCell::new(EditVisit {
        editor,
        state,
        store,
    }));
    let owner =
        unsafe { Owner::session(|out: *mut Shell| out.write(Shell(visit.clone()))) }.unwrap();
    app.replace(owner);
    for cancel in [true, false] {
        app.activity_loop();
        assert!(matches!(
            app.navigation.current(),
            Some(Target::Keyboard(_))
        ));
        keyboard_tests::files_keyboard(app, cancel);
        assert_eq!(app.navigation.parent_count(), 0);
        let v = visit.borrow();
        assert_eq!(
            v.store.vector.field(0, 0),
            if cancel { &b"one"[..] } else { b"on" }
        );
        assert_eq!(v.store.file.events.contains(&"write"), !cancel);
    }
    dialog_tests::drop_app();
    assert_eq!(Rc::strong_count(&visit), 1);
}

fn text(s: &str) -> Text {
    Text::copy(s.as_bytes()).unwrap()
}
#[derive(Default)]
struct Client {
    model_locked: std::rc::Rc<std::cell::Cell<bool>>,
    calls: Vec<String>,
    fail: bool,
}
impl browser::Client for Client {
    type Book = usize;
    type Error = u16;
    fn resolve(&self, base: &[u8], path: &[u8]) -> Option<Text> {
        assert!(!path.contains(&b'{'));
        let mut out = Text::default();
        let base = if path.starts_with(b"https://") {
            &[][..]
        } else {
            base
        };
        out.assign_parts(&[base, path]).ok()?;
        Some(out)
    }
    fn expand(&self, template: &[u8], query: &[u8]) -> Option<Text> {
        assert_eq!((template, query), (&b"?q={searchTerms}"[..], &b"a b"[..]));
        Some(text("?q=a%20b"))
    }
    fn search_template(&mut self, url: &[u8]) -> Option<Text> {
        assert_eq!(url, b"https://example.invalid/search");
        Some(text("?q={searchTerms}"))
    }
    fn release_entries(&mut self) {
        self.calls.push("free rows".into())
    }
    fn fetch(&mut self, url: &[u8]) -> Result<browser::Feed, u16> {
        assert!(!self.model_locked.get());
        self.calls
            .push(format!("GET {}", std::str::from_utf8(url).unwrap()));
        if self.fail {
            return Err(401);
        }
        Ok(browser::Feed {
            description: text("search"),
            pages: [text("prev"), text("prev"), text("next"), text("last")],
            ..Default::default()
        })
    }
    fn tokens_dirty(&self) -> bool {
        self.fail
    }
    fn persist_tokens(&mut self) -> bool {
        assert!(!self.model_locked.get());
        self.calls.push("persist".into());
        false
    }
    fn install_rows(&mut self, account: bool) -> usize {
        self.calls.push(format!("account={account}"));
        3
    }
    fn retain_book(&self, index: usize) -> Option<usize> {
        (index < 3).then_some(index)
    }
    fn release_fonts(&mut self) {
        self.calls.push("free fonts".into())
    }
    fn publication(&mut self, book: &mut usize, _: &[u8]) {
        self.calls.push(format!("publication {book}"));
    }
    fn load_cover(&mut self, _: &usize) -> Option<Text> {
        Some(text("cover.png"))
    }
    fn remove_if_present(&mut self, path: &[u8]) {
        assert_eq!(path, b"cover.png");
        self.calls.push("cleanup".into())
    }
}
#[test]
fn search_page_navigation_back_and_failed_handshake() {
    use browser::Route::*;
    let mut b = browser::Browser::new(Client::default(), text("https://example.invalid/"));
    let mut m = Model::<u32>::new(State::new(BROWSER, -1, 0));
    assert_eq!(b.browse(&mut m), Ok(true));
    assert_eq!(
        b.client.calls,
        ["free rows", "GET https://example.invalid/", "account=true"]
    );
    assert_eq!(b.feed.mask(), 14);
    assert_eq!(b.page(0), Stay);
    assert_eq!(b.search(&mut m.state, None), Redraw);
    assert_eq!(b.search(&mut m.state, Some(b"")), Redraw);
    assert_eq!(b.search(&mut m.state, Some(b"a b")), Browse);
    assert_eq!(b.browse(&mut m), Ok(true));
    assert_eq!(
        &b.client.calls[3..],
        [
            "free rows",
            "GET https://example.invalid/search?q=a%20b",
            "account=false"
        ]
    );
    assert_eq!(b.page(2), Browse);
    assert_eq!(b.query(), b"a b");
    assert_eq!(b.follow(b"sub"), Browse);
    assert!(b.query().is_empty());
    assert_eq!(b.back(true), Home);
    for q in [b"a b".as_slice(), b"a b", b""] {
        assert_eq!(b.back(false), Browse);
        assert_eq!(b.query(), q);
    }
    assert_eq!(b.back(false), Home);
    b.client.fail = true;
    assert_eq!(b.browse(&mut m), Err(401));
    assert_eq!(b.client.calls.last().unwrap(), "persist");
    assert_eq!(m.state.mode, ERROR);
}

#[test]
fn publication_is_owned_until_return_and_cover_removed_once() {
    use browser::Route::*;
    for accepted in [Some(true), Some(false), None] {
        let mut b = browser::Browser::new(Client::default(), text("base"));
        let mut m = Model::<u32>::new(State::new(BROWSER, -1, 0));
        assert_eq!(b.details(&mut m, 3, |_, _| unreachable!()), Stay);
        let route = b.details(&mut m, 2, |book, path| {
            assert_eq!(*book, 2);
            assert_eq!(path.unwrap().bytes(), b"cover.png");
            accepted.is_some()
        });
        if let Some(ok) = accepted {
            assert_eq!(b.client.calls, ["free rows", "free fonts", "publication 2"]);
            assert_eq!(route, Stay);
            assert_eq!(
                b.returned(!ok),
                if ok {
                    Return::Acquire(2)
                } else {
                    Return::Reload
                }
            );
            assert_eq!(b.client.calls.last().unwrap(), "cleanup");
            assert_eq!(b.returned(false), Return::Stay);
        } else {
            assert_eq!(route, Failed);
            assert_eq!(m.state.mode, ERROR);
            assert_eq!(b.client.calls.last().unwrap(), "cleanup");
            assert_eq!(b.returned(false), Return::Stay);
        }
        b.exit();
        assert_eq!(b.client.calls.iter().filter(|c| *c == "cleanup").count(), 1);
    }
}

#[derive(Default)]
struct Plugin {
    restore: Option<usize>,
    calls: Vec<String>,
    responses: std::collections::VecDeque<i32>,
    refused: bool,
    open: bool,
    missing_response: bool,
}
impl plugins::Catalog for Plugin {
    fn remove_response(&mut self) {
        self.calls.push("remove".into())
    }
    fn discover(&mut self) -> (bool, bool) {
        self.calls.push("discover".into());
        (false, false)
    }
    fn refresh_subscriptions(&mut self) -> Option<usize> {
        assert_eq!(crate::plugin::catalog_fixture::subscriptions(), 0b10001);
        self.calls.push("subscriptions".into());
        self.restore
    }
    fn open_session(&mut self, reuse: bool) {
        assert!(!self.open);
        self.open = true;
        self.calls.push(format!("open {reuse}"));
    }
    fn load_manifest(&mut self, _: usize) -> Option<plugins::Manifest> {
        self.calls.push("manifest".into());
        Some(plugins::Manifest {
            lists: 1,
            dynamic: true,
            xml: false,
            device_code: true,
        })
    }
    fn reparse_response(&mut self) -> bool {
        assert!(!self.open);
        self.calls.push("parse".into());
        !self.missing_response
    }
    fn item_count(&self) -> usize {
        3
    }
    fn item_id(&self, index: usize) -> &[u8] {
        [b"a", b"a", b"b"][index]
    }
    fn release_session(&mut self) {
        self.open = false;
        self.calls.push("release".into())
    }
    fn picker_row(&self, i: usize) -> Option<(u32, bool)> {
        [(1, true), (2, true), (0, false)].get(i).copied()
    }
    fn readme(&mut self, _: usize, limit: usize) -> Option<(&[u8], Text)> {
        assert_eq!(limit, 16384);
        Some((b"Setup", text("instructions")))
    }
    fn credentials(&mut self, previous: Option<i32>) -> Result<(), i32> {
        self.calls.push(format!("auth {previous:?}"));
        if self.refused {
            Err(-2)
        } else if crate::plugin::catalog_fixture::tokenless(previous)
            || matches!(previous, Some(401 | 403))
        {
            Ok(())
        } else {
            Err(0)
        }
    }
    fn request_to_file(&mut self) -> i32 {
        self.calls.push("request".into());
        self.responses.pop_front().unwrap()
    }
    fn hide_prompt_and_save(&mut self) {
        self.calls.push("hide".into())
    }
}
#[test]
fn plugin_session_picker_list_search_xml_details_and_return() {
    use plugins::Action::*;
    let mut p = plugins::Plugins::default();
    let mut host = Plugin {
        restore: Some(1),
        ..Default::default()
    };
    let mut s = State::new(PLUGINS, -1, 0);
    p.picker(&mut s, &mut host);
    assert_eq!(
        host.calls,
        ["remove", "discover", "subscriptions", "release"]
    );
    assert_eq!(s.list.selected, 2);
    assert_eq!(p.back(&mut s, true), Home);
    assert_eq!(p.back(&mut s, false), Finish);
    assert_eq!(p.pick(&host, 0), HubMenu);
    assert_eq!(p.pick(&host, 1), Catalog(0));
    assert_eq!(p.pick(&host, 2), Readme(1));
    assert_eq!(p.pick(&host, 3), Stay);
    assert!(p.readme(&mut host, 1, |title, t| title == b"Setup"
        && t.bytes() == b"instructions"));
    assert!(!p.readme(&mut host, 1, |_, _| false));
    assert_eq!(p.hub_option(&mut host, 0), InstallHub);
    assert_eq!(p.hub_return(&mut s, true, true), Picker);
    assert_eq!(s.ignore_back, 1);
    assert_eq!(p.hub_option(&mut host, 1), Picker);
    assert_eq!(host.calls.last().unwrap(), "hide");
    p.index_pending = true;
    assert_eq!(p.start(&mut s, &mut host, |_| Err(403)), NoToken);
    assert_eq!(p.start(&mut s, &mut host, |_| Ok(2)), Lists);
    assert_eq!(p.notice(&mut s, 1, false, || unreachable!()), Stay);
    assert_eq!(p.notice(&mut s, 1, true, || false), Start);
    s.set_mode(BROWSING);
    assert_eq!(p.back(&mut s, false), Start);
    p.lists = 1;
    assert_eq!(p.start(&mut s, &mut host, |_| unreachable!()), List(0));
    assert_eq!(p.notice(&mut s, 0, false, || unreachable!()), Picker);
    assert_eq!(p.search(&mut s, b"q"), Fetch(1));
    assert_eq!(p.back(&mut s, false), Start);
    assert_eq!(s.current_list, 0);
    s.plugin_flags = XML;
    p.xml_path = text("root");
    assert_eq!(p.directory(&s, text("child")), Fetch(1));
    assert_eq!(p.back(&mut s, false), Fetch(1));
    assert_eq!(p.xml_path.bytes(), b"root");
    for (cancel, n, expected) in [
        (true, 2, Return::Stay),
        (false, 1, Return::Stay),
        (false, 2, Return::Download(1)),
    ] {
        assert!(!p.details(1, 2, || false));
        assert!(p.details(1, 2, || true));
        assert_eq!(p.returned(cancel, n), expected);
    }
    p.exit(&mut host);
    assert_eq!(&host.calls[host.calls.len() - 2..], ["release", "remove"]);
}

#[test]
fn credential_retry_once_and_response_cleanup() {
    let p = plugins::Plugins::default();
    for (status, result, removed) in [
        (207, Ok(()), false),
        (403, Err(plugins::Action::NoToken), true),
        (500, Err(plugins::Action::Error), true),
        (-2, Err(plugins::Action::Error), false),
    ] {
        let mut host = Plugin {
            responses: [401, status].into(),
            ..Default::default()
        };
        assert_eq!(p.fetch(&mut host), result);
        assert_eq!(
            &host.calls[..4],
            ["auth None", "request", "auth Some(401)", "request"]
        );
        assert_eq!(host.calls.len(), 4 + usize::from(removed));
    }
    let mut host = Plugin {
        refused: true,
        ..Default::default()
    };
    assert_eq!(p.fetch(&mut host), Err(plugins::Action::Error));
    assert_eq!(host.calls, ["auth None"]);
}

struct Hub {
    calls: Vec<String>,
    fail: usize,
    existed: bool,
}
impl Hub {
    fn step(&mut self, op: String) -> Result<(), usize> {
        self.calls.push(op);
        if self.calls.len() == self.fail {
            Err(self.fail)
        } else {
            Ok(())
        }
    }
}
impl plugins::Hub for Hub {
    type Failure = usize;
    fn prepare_directories(&mut self) -> Result<bool, usize> {
        self.step("mkdir".into())?;
        Ok(self.existed)
    }
    fn remove_staged(&mut self, file: &str) {
        self.calls.push(format!("remove {file}"))
    }
    fn download(&mut self, file: &str) -> Result<(), usize> {
        self.step(format!("download {file}"))
    }
    fn remove_directory(&mut self) {
        self.calls.push("rmdir".into())
    }
    fn marker(&mut self, write: bool) -> Result<(), usize> {
        self.step(format!("marker {write}"))
    }
    fn replace(&mut self, file: &str) -> Result<(), usize> {
        self.step(format!("replace {file}"))
    }
}

#[test]
fn hub_install_and_update_keep_marker_and_cleanup_order() {
    let mut success = Hub {
        calls: vec![],
        fail: 0,
        existed: false,
    };
    assert_eq!(plugins::install(&mut success), Ok(()));
    let files = ["manifest.json", "device.json", "plugin.js", "README.md"];
    let mut expected = vec!["mkdir".to_string()];
    for prefix in ["remove", "download", "replace"] {
        if prefix == "replace" {
            expected.push("marker true".into())
        }
        expected.extend(files.map(|s| format!("{prefix} {s}")));
    }
    expected.push("marker false".into());
    assert_eq!(success.calls, expected);
    for existed in [true, false] {
        for fail in [1, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15] {
            let mut hub = Hub {
                calls: vec![],
                fail,
                existed,
            };
            assert_eq!(plugins::install(&mut hub), Err(fail));
            let mut calls = expected[..fail].to_vec();
            if (6..15).contains(&fail) {
                calls.extend_from_slice(&expected[1..5])
            }
            if (6..10).contains(&fail) && !existed {
                calls.push("rmdir".into())
            }
            assert_eq!(hub.calls, calls);
        }
    }
}

#[test]
fn presenter_publishes_hits_after_install_and_rejects_failed_source() {
    use core::ffi::{c_char, c_void};
    use row_presenter::{Commands, Failure, Surface};
    use xp_ui::{
        catalog::{
            ffi::{DataRow, Services},
            view::Layout,
        },
        scene::{Command, Error, Rect},
    };
    struct Panel<'a> {
        source: Option<u8>,
        fail: bool,
        transfers: u8,
        locked: &'a std::cell::Cell<bool>,
    }
    struct Guard<'a>(&'a std::cell::Cell<bool>);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            self.0.set(false)
        }
    }
    impl Surface<u8> for Panel<'_> {
        fn source(&self) -> Option<u8> {
            self.source
        }
        fn forget(&mut self, source: u8) {
            assert_eq!(self.source.take(), Some(source))
        }
        fn uses_bands(&self) -> bool {
            true
        }
        fn wait_for_input(&self) -> bool {
            true
        }
        fn requeue(&mut self) {
            panic!()
        }
        fn transfer(&mut self) {
            assert!(!self.locked.get());
            self.transfers += 1
        }
    }
    impl scene::Renderer<u8> for Panel<'_> {
        fn install(&mut self, _: &State, commands: &[Command]) -> Result<u8, Error> {
            assert!(self.locked.get());
            assert!(!commands.is_empty());
            if self.fail {
                return Err(Error::Invalid);
            }
            self.source = Some(1);
            Ok(1)
        }
    }
    unsafe extern "C" fn row(_: *mut c_void, _: u16, out: *mut DataRow) -> u8 {
        (*out).label = c"row".as_ptr();
        1
    }
    unsafe extern "C" fn label(_: *mut c_void, _: u32) -> *const c_char {
        c"label".as_ptr()
    }
    unsafe extern "C" fn width(_: *mut c_void, _: *const c_char, _: i32, _: u8) -> i32 {
        18
    }
    unsafe extern "C" fn height(
        _: *mut c_void,
        _: *const c_char,
        _: i32,
        _: u8,
        _: u8,
        _: i16,
    ) -> i32 {
        12
    }
    unsafe extern "C" fn line(_: *mut c_void, _: i32) -> i32 {
        12
    }
    let services = Services {
        context: core::ptr::null_mut(),
        row: Some(row),
        text: Some(label),
        width: Some(width),
        height: Some(height),
        line: Some(line),
        count: 20,
        reserved: 0,
    };
    let screen = Rect {
        x: 0,
        y: 0,
        w: 480,
        h: 800,
    };
    let mut layout = Layout {
        safe: screen,
        header_height: 40,
        hints_height: 40,
        ..Default::default()
    };
    layout.list.screen = screen;
    layout.list.area = screen;
    layout.list.row_height = 36;
    for kind in [SERVERS, EDITOR, BROWSER, PLUGINS, HUB] {
        let locked = std::cell::Cell::new(true);
        let mut panel = Panel {
            source: None,
            fail: false,
            transfers: 0,
            locked: &locked,
        };
        let mut commands = Commands::default();
        let mut model = Model::new(State::new(kind, -1, 0));
        unsafe {
            scene::render(
                &mut model,
                &mut commands,
                &mut panel,
                layout,
                services,
                Guard(&locked),
            )
        }
        .unwrap();
        assert!(model.hits().unwrap().rows > 0);
        assert!(commands.len() <= 128 && commands.len() % 16 == 0);
        locked.set(true);
        panel.fail = true;
        assert!(matches!(
            unsafe {
                scene::render(
                    &mut model,
                    &mut commands,
                    &mut panel,
                    layout,
                    services,
                    Guard(&locked),
                )
            },
            Err(Failure::Rejected(_))
        ));
        assert_eq!(panel.transfers, 1);
        assert!(model.hits().is_none() && model.gate.failed() && panel.source.is_none());
    }
}

#[test]
fn sleep_owns_the_detached_cover_until_its_last_replay() {
    let mut b = browser::Browser::new(Client::default(), text("base"));
    let mut m = Model::<u32>::new(State::new(BROWSER, -1, 0));
    b.details(&mut m, 0, |_, _| true);
    let path = b.take_sleep_cover().unwrap();
    assert_eq!(b.returned(true), Return::Reload);
    b.exit();
    assert!(!b.client.calls.iter().any(|s| s == "cleanup"));
    assert_eq!(path.bytes(), b"cover.png");
}

#[test]
fn details_description_stays_open_and_only_confirmation_acquires() {
    use crate::app::TransitionKind;
    use xp_ui::{model, utility};
    type Log = Rc<RefCell<Vec<&'static str>>>;
    struct Parent(Log);
    struct View(Log, RefCell<utility::State>);
    impl details::View for View {
        fn enter(&self) {
            self.0.borrow_mut().push("enter")
        }
        fn update(&self, input: Input) -> model::Effect {
            self.1
                .borrow_mut()
                .update(&input, None, &utility::Feedback::default())
                .navigation
        }
        fn description(&self) -> bool {
            let copied = Text::copy(b"description").is_ok();
            self.0.borrow_mut().push("description");
            copied
        }
        fn render(&self, _: &mut abi::RenderToken) -> bool {
            true
        }
        fn exit(&self) {
            assert!(keyboard_tests::wifi_locked());
            self.0.borrow_mut().push("exit")
        }
    }
    impl Drop for View {
        fn drop(&mut self) {
            self.0.borrow_mut().push("drop")
        }
    }
    impl Session for Parent {
        fn facts(&self) -> abi::LegacyFacts {
            abi::LegacyFacts {
                kind: abi::OPDS,
                ..unsafe { core::mem::zeroed() }
            }
        }
        fn enter(&self, _: &App) {}
        fn input(&self, _: &App, _: Input) {}
        fn render(&self, _: &mut abi::RenderToken) -> bool {
            true
        }
        fn exit(&self) {}
        fn take_result(&self) -> ActivityResult {
            ActivityResult::Closed
        }
        fn failed_push(&self) {
            panic!()
        }
        fn returned(&self, _: &App, result: ActivityResult) {
            assert!(!keyboard_tests::wifi_locked());
            self.0.borrow_mut().push(match details::cancelled(result) {
                Some(true) => "cancel",
                Some(false) => "accept",
                None => "memory",
            });
        }
    }
    let _serial = dialog_tests::APP_LOCK.lock().unwrap();
    let app = keyboard_tests::build_app();
    let log = Log::default();
    app.replace(unsafe { Owner::session(|p: *mut Parent| p.write(Parent(log.clone()))) }.unwrap());
    use super::super::home_test_allocator::{arm, disarm};
    for (key, expected) in [
        (model::BACK, "cancel"),
        (model::CONFIRM, "accept"),
        (0, "memory"),
    ] {
        let mut state = utility::State {
            kind: utility::Screen::Details as u8,
            ..Default::default()
        };
        assert!(state.init());
        assert!(details::push(app, View(log.clone(), RefCell::new(state))));
        assert!(app.navigation.drain(app));
        let Some(Target::Session(target)) = app.navigation.current() else {
            panic!()
        };
        for released in [model::RIGHT, key] {
            if key == 0 {
                arm(0);
            }
            unsafe { target.as_ref() }.input(
                app,
                Input {
                    released,
                    ..Default::default()
                },
            );
            if key == 0 {
                assert!(disarm().1);
                assert_eq!(app.navigation.pending_kind(), TransitionKind::Pop);
                break;
            }
            if released == model::RIGHT {
                assert_eq!(app.navigation.pending_kind(), TransitionKind::None)
            }
        }
        assert!(app.navigation.drain(app));
        assert_eq!(
            log.take(),
            ["enter", "description", "exit", "drop", expected]
        );
    }
    dialog_tests::drop_app();
}

#[test]
fn plugin_download_reuses_response_and_reselects_only_unique_ids() {
    use plugins::Action::*;
    let mut p = plugins::Plugins::default();
    let mut host = Plugin::default();
    let mut s = State::new(PLUGINS, -1, 0);
    p.picker(&mut s, &mut host);
    host.calls.clear();
    assert_eq!(p.enter(&mut s, &mut host, 0), CheckWifi);
    assert_eq!(p.enter(&mut s, &mut host, 0), Stay);
    assert_eq!(host.calls, ["open true", "manifest"]);
    let mut responses = [Err(401), Ok(3)].into_iter();
    assert_eq!(
        p.start(&mut s, &mut host, |_| responses.next().unwrap()),
        Lists
    );
    assert!(responses.next().is_none());
    s.set_mode(DOWNLOADING);
    s.page = 2;
    for (ok, id, want) in [(false, b"b", 0), (true, b"a", 0), (true, b"b", 2)] {
        host.calls.clear();
        assert!(p.after_download(&mut s, &mut host, ok, id));
        assert_eq!(s.list.selected, want);
        assert_eq!(host.calls, ["release", "parse", "open false"]);
    }
    host.missing_response = true;
    assert!(!p.after_download(&mut s, &mut host, true, b"b"));
    assert!(!host.open);
}

#[test]
fn model_lock_does_not_span_sd_tls_or_child_push() {
    struct Locked {
        model: Model<u32>,
        held: Rc<std::cell::Cell<bool>>,
    }
    impl row_presenter::Lock<State, Hits, u32> for Locked {
        fn with<T>(&mut self, f: impl FnOnce(&mut Model<u32>) -> T) -> T {
            assert!(!self.held.replace(true));
            let out = f(&mut self.model);
            self.held.set(false);
            out
        }
    }
    let held = Rc::new(std::cell::Cell::new(false));
    let mut lock = Locked {
        model: Model::new(State::new(SERVERS, -1, 0)),
        held: held.clone(),
    };
    let mut store = servers(br#"{"servers":[{"name":"test","password":"test"}]}"#);
    store.file.model_locked = held.clone();
    editor::reload(&mut lock, &mut store, SERVER_ENTER);
    assert!(store.file.events.contains(&"write"));
    lock.model = Model::new(State::new(BROWSER, -1, 0));
    let mut b = browser::Browser::new(Client::default(), text("base"));
    b.client.model_locked = held.clone();
    assert_eq!(b.browse(&mut lock), Ok(true));
    assert_eq!(
        b.details(&mut lock, 2, |_, _| {
            assert!(!held.get());
            true
        }),
        browser::Route::Stay
    );
    assert_eq!(b.returned(true), Return::Reload);
    b.client.fail = true;
    assert_eq!(b.browse(&mut lock), Err(401));
    assert_eq!(lock.model.state.mode, ERROR);
}

#[test]
fn details_owner_denial_releases_the_cover_and_allows_another_visit() {
    use super::super::home_test_allocator::{arm, disarm};
    use xp_core::i18n::ids::STR_MEMORY_ERROR;
    struct Denied;
    impl details::View for Denied {
        fn enter(&self) {
            unreachable!()
        }
        fn exit(&self) {
            unreachable!()
        }
        fn description(&self) -> bool {
            unreachable!()
        }
        fn render(&self, _: &mut abi::RenderToken) -> bool {
            unreachable!()
        }
        fn update(&self, _: Input) -> xp_ui::model::Effect {
            unreachable!()
        }
    }
    let _serial = dialog_tests::APP_LOCK.lock().unwrap();
    let app = keyboard_tests::build_app();
    let deny_owner = || {
        arm(0);
        let pushed = details::push(app, Denied);
        assert!(disarm().1);
        assert!(!pushed);
        assert_eq!(
            app.navigation.pending_kind(),
            crate::app::TransitionKind::None
        );
        pushed
    };
    let mut b = browser::Browser::new(Client::default(), text("base"));
    let mut model = Model::<u32>::new(State::new(BROWSER, -1, 0));
    assert_eq!(
        b.details(&mut model, 2, |_, _| deny_owner()),
        browser::Route::Failed
    );
    assert_eq!(model.state.mode, ERROR);
    assert_eq!(b.client.calls.last().unwrap(), "cleanup");
    assert_eq!(b.returned(false), Return::Stay);
    assert_eq!(b.details(&mut model, 2, |_, _| true), browser::Route::Stay);
    assert_eq!(b.returned(true), Return::Reload);
    let mut plugin = plugins::Plugins::default();
    assert!(!plugin.details(0, 1, deny_owner));
    assert_eq!(plugin.returned(false, 1), Return::Stay);
    assert!(plugin.details(0, 1, || true));
    assert_eq!(plugin.returned(true, 1), Return::Stay);
    dialog_tests::drop_app();

    for id in [STR_MEMORY_ERROR, 0] {
        for detail in [&b""[..], b"extra"] {
            let mut message = text("old");
            arm(0);
            error_text(&mut message, id, b"Memory error", detail);
            assert_eq!(disarm().1, id != STR_MEMORY_ERROR);
            assert!(message.is_empty());
        }
    }
}

#[test]
fn server_editor_does_not_save_partial_fields_on_allocation_failure() {
    use super::super::home_test_allocator::{arm, disarm};
    let mut store = servers(b"");
    let mut state = State::new(EDITOR, -1, 0);
    let mut editor = Editor::enter(&mut state, &store.vector).unwrap();
    for (row, skip) in [(0, 0), (4, 0), (4, 1)] {
        arm(skip);
        let effect = editor.edit(&mut state, &mut store, row, b"example: value");
        assert!(disarm().1);
        assert_eq!(effect, Effect::MemoryError);
        assert!(editor.prefill(row, false).unwrap().is_empty());
        assert_eq!(store.vector.count(), 0);
    }
}

#[test]
fn server_editor_rejects_partial_entry_and_keyboard_prefill() {
    use super::super::home_test_allocator::{arm, disarm};
    let mut store = servers(br#"{"servers":[{"name":"one","url":"https://fixture"}]}"#);
    store.reload();
    for skip in 0..2 {
        let mut state = State::new(EDITOR, 0, 0);
        arm(skip);
        let editor = Editor::enter(&mut state, &store.vector);
        assert!(disarm().1);
        assert!(editor.is_none());
    }
    let mut state = State::new(EDITOR, 0, 0);
    let editor = Editor::enter(&mut state, &store.vector).unwrap();
    arm(0);
    let initial = editor.prefill(0, false);
    assert!(disarm().1);
    assert!(initial.is_none());
    assert_eq!(editor.prefill(0, false).unwrap().bytes(), b"one");
}
