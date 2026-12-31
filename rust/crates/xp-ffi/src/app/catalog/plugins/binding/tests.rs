#![forbid(unsafe_code)]

use super::*;
use crate::app::home_test_allocator::quiet;
use install::Failure;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
    fmt::Write,
    rc::Rc,
};
use xp_ui::catalog::state::{BROWSING, DOWNLOADING, PLUGINS};

mod memory;
mod visit;

// File and directory iterators can outlive a move of the card.
#[derive(Default)]
struct Trace {
    reads: RefCell<Vec<usize>>,
    memory: Cell<bool>,
}
struct File {
    raw: Bytes,
    directory: bool,
    short: bool,
    cursor: usize,
    fail: Option<usize>,
    trace: Rc<Trace>,
}
impl Drop for File {
    fn drop(&mut self) {
        self.trace.reads.borrow_mut().push(1)
    }
}
impl Reader for File {
    fn file_size(&self) -> Option<usize> {
        (!self.directory).then_some(self.raw.len())
    }
    fn read(&mut self, buf: &mut [u8]) -> isize {
        self.trace.reads.borrow_mut().push(buf.len());
        if Some(self.cursor) == self.fail {
            return -1;
        }
        let n = buf
            .len()
            .min(self.raw.len() - self.cursor)
            .saturating_sub(usize::from(self.short));
        buf[..n].copy_from_slice(&self.raw[self.cursor..self.cursor + n]);
        self.cursor += n;
        n as isize
    }
}
struct Reply {
    status: i32,
    data: Bytes,
    check: fn(&Spec, usize, Option<&[u8]>) -> bool,
}
#[derive(Default)]
struct Card {
    fs: BTreeMap<Bytes, Bytes>,
    ops: String,
    deny: [usize; 2],
    replies: VecDeque<Reply>,
    requests: usize,
    trace: Rc<Trace>,
    largest: Option<usize>,
    short: bool,
    fail: Option<usize>,
    closed: bool,
    session: Option<bool>,
    file_status: VecDeque<i32>,
    files: usize,
    hidden: bool,
    reads: Vec<Bytes>,
    events: usize,
    table: Option<Box<Table>>,
    // A missing reply is a failed exchange instead of a test failure.
    lenient: bool,
}
/// The allocation a device HAL step makes for its argument (device.rs `c`,
/// the read buffer, the header list); a failure is noted as Device does.
fn device_copy(memory: &Cell<bool>, n: usize) -> bool {
    let mut copy = Vec::<u8>::new();
    let ok = copy.try_reserve_exact(n).is_ok();
    if !ok {
        memory.set(true)
    }
    ok
}
/// openNextFile names, each copied as Directory::next does.
struct Names {
    names: std::vec::IntoIter<(Bytes, bool)>,
    trace: Rc<Trace>,
}
impl Iterator for Names {
    type Item = (Bytes, bool);
    fn next(&mut self) -> Option<(Bytes, bool)> {
        let item = {
            let _quiet = quiet();
            self.names.next()?
        };
        device_copy(&self.trace.memory, item.0.len()).then_some(item)
    }
}
impl Card {
    fn path(&self, p: &[u8]) -> bool {
        device_copy(&self.trace.memory, p.len() + 1)
    }
    fn call(&mut self, op: char) -> bool {
        self.ops.push(op);
        !self.deny.contains(&self.ops.len())
    }
    fn put(&mut self, key: &[u8], v: &[u8]) {
        self.fs.insert(key.to_vec(), v.to_vec());
    }
    fn reply(&mut self, status: i32, body: &[u8]) {
        self.replies.push_back(Reply {
            status,
            data: body.to_vec(),
            check: |_, _, _| true,
        })
    }
}
impl FilesIo for Card {
    fn read(&mut self, p: &[u8], n: usize) -> Option<Bytes> {
        if !self.path(p) {
            return None;
        }
        let raw = {
            let _quiet = quiet();
            self.reads.push(p.to_vec());
            self.fs.get(p).filter(|s| s.len() <= n).cloned()?
        };
        device_copy(&self.trace.memory, raw.len()).then_some(raw)
    }
    fn write(&mut self, p: &[u8], value: &[u8]) -> bool {
        if !self.path(p) {
            return false;
        }
        let _quiet = quiet();
        if !self.call('w') {
            return false;
        }
        self.put(p, if value == b"installing" { b"i" } else { value });
        true
    }
    fn memory(&self) {
        self.trace.memory.set(true)
    }
    fn out_of_memory(&self) -> bool {
        self.trace.memory.get()
    }
}
impl Disk for Card {
    type Directory = Names;
    fn open_dir(&mut self, p: &[u8]) -> Option<Self::Directory> {
        if !self.path(p) {
            return None;
        }
        let _quiet = quiet();
        let root = join(&[p, b"/"])?;
        let names = self
            .fs
            .iter()
            .filter_map(|(key, v)| {
                let name = key.strip_prefix(&root[..])?;
                (!name.contains(&b'/')).then(|| (name.to_vec(), v == b"d"))
            })
            .collect::<Vec<_>>()
            .into_iter();
        Some(Names {
            names,
            trace: self.trace.clone(),
        })
    }
    fn exists(&mut self, p: &[u8]) -> bool {
        self.path(p) && self.fs.contains_key(p)
    }
}
impl Client for Card {
    fn request(&mut self, r: &Spec, n: usize, file: Option<&[u8]>) -> (i32, Bytes) {
        if file.is_some_and(|p| !self.path(p)) || !device_copy(&self.trace.memory, r.headers.len())
        {
            return (-1, vec![]);
        }
        let quiet = quiet();
        self.requests += 1;
        let Some(reply) = self.replies.pop_front() else {
            assert!(self.lenient, "unexpected exchange");
            return (-1, vec![]);
        };
        assert!((reply.check)(r, n, file));
        if reply.data.len() > n {
            return (-1, vec![]);
        }
        if let Some(p) = file {
            assert!(self.session.is_some() && p == RESPONSE && n == 1024 * 1024);
            self.put(p, &reply.data);
            (reply.status, vec![])
        } else {
            drop(quiet);
            // transport::run copies the body out before the release.
            if !device_copy(&self.trace.memory, reply.data.len()) {
                return (-1, vec![]);
            }
            (reply.status, reply.data)
        }
    }
}
impl Hal for Card {
    type File = File;
    fn open(&mut self, p: &[u8]) -> Option<File> {
        if !self.path(p) {
            return None;
        }
        let _quiet = quiet();
        assert!(p == RESPONSE || p.ends_with(b"/README.md"));
        let raw = self.fs.get(p)?;
        let mut trace = self.trace.reads.borrow_mut();
        assert!(trace.is_empty() || trace.last() == Some(&1));
        trace.push(0);
        Some(File {
            raw: raw.clone(),
            directory: raw == b"d",
            short: self.short,
            cursor: 0,
            fail: self.fail,
            trace: self.trace.clone(),
        })
    }
    fn largest_block(&self) -> usize {
        self.largest.unwrap_or(usize::MAX)
    }
    fn session(&mut self, reuse: Option<bool>) {
        assert!(reuse.is_none() || self.session.is_none());
        // The physical session constructor returns null on allocation failure.
        self.session = reuse.filter(|_| device_copy(&self.trace.memory, 1));
        self.closed = self.session.is_none()
    }
    fn remove(&mut self, p: &[u8]) -> bool {
        if !self.path(p) {
            return false;
        }
        let _quiet = quiet();
        self.call('x') && self.fs.remove(p).is_some()
    }
    fn mkdir(&mut self, p: &[u8]) -> bool {
        if !self.path(p) {
            return false;
        }
        let _quiet = quiet();
        if !self.call('m') {
            return false;
        }
        self.put(p, b"d");
        true
    }
    fn directory(&mut self, p: &[u8]) -> bool {
        self.path(p) && self.fs.get(p).is_some_and(|v| v == b"d")
    }
    fn rmdir(&mut self, p: &[u8], recursive: bool) -> bool {
        if !self.path(p) {
            return false;
        }
        let _quiet = quiet();
        if !self.call('r') {
            return false;
        }
        let sub = join(&[p, b"/"]).unwrap();
        if recursive {
            self.fs.retain(|k, _| !k.starts_with(&sub))
        }
        if self.fs.keys().any(|k| k.starts_with(&sub)) {
            return false;
        }
        self.fs.remove(p).is_some()
    }
    fn replace_all(&mut self, staged: &[Bytes]) -> Result<(), usize> {
        // Device::replace_all: two path copies before the first move.
        let Some(longest) = staged.iter().map(Vec::len).max() else {
            return Ok(());
        };
        if !device_copy(&self.trace.memory, longest + 1)
            || !device_copy(&self.trace.memory, longest + 1)
        {
            return Err(0);
        }
        let _quiet = quiet();
        for (i, s) in staged.iter().enumerate() {
            if !self.call('s') {
                return Err(i);
            }
            let v = self.fs.remove(s).unwrap();
            self.fs.insert(s[..s.len() - 4].to_vec(), v);
        }
        Ok(())
    }
    fn hide_prompt(&mut self) {
        self.hidden = true
    }
    fn hidden(&self) -> bool {
        self.hidden
    }
    fn install_file(&mut self, r: &RequestBytes, p: &[u8]) -> Result<(), Failure> {
        if !device_copy(&self.trace.memory, r.spec.headers.len()) {
            return Err(Failure::File);
        }
        let _quiet = quiet();
        assert!(self.session.is_none() && r.spec.method == b"GET");
        self.files += 1;
        if !self.call('g') {
            return Err(Failure::Transfer(1, 0));
        }
        match self.file_status.pop_front().unwrap_or(200) {
            200 => {
                self.put(p, b"n");
                Ok(())
            }
            0 => Err(Failure::Cancelled),
            code @ (401 | 403) => Err(Failure::Transfer(4, code)),
            code => Err(Failure::Transfer(1, code)),
        }
    }
    fn downloaded(&mut self, plugin: &[u8], dest: &[u8], title: &[u8]) {
        if [plugin, dest, title].iter().all(|v| self.path(v)) {
            self.events += 1
        }
    }
    fn table(&mut self) -> *mut Table {
        let _quiet = quiet();
        &mut **self.table.get_or_insert_with(|| Box::new(empty_table()))
    }
    fn clear_book(&mut self, dest: &[u8]) {
        self.path(dest);
    }
    fn sanitize(&self, name: &[u8]) -> Bytes {
        if !device_copy(&self.trace.memory, name.len()) {
            return Bytes::new();
        }
        let _quiet = quiet();
        name.to_vec()
    }
    fn digest(&self, _: &[u8]) -> [u8; 32] {
        [b'a'; 32]
    }
    fn reset_memory(&mut self) {
        self.trace.memory.set(false)
    }
}

fn identity() -> Identity<'static> {
    Identity {
        family: b"crosspoint",
        version: b"test",
        api: 1,
        capabilities: b"catalog.lists,catalog.notices",
    }
}
fn setup(raw: &[u8]) -> (Binding<'static, Card>, Plugins, State) {
    let mut io = Card::default();
    io.put(b"/plugins/a", b"d");
    io.put(b"/plugins/a/device.json", raw);
    let mut binding = Binding::new(io, identity());
    let mut visit = Plugins::default();
    let mut state = State::new(PLUGINS, -1, 0);
    visit.picker(&mut state, &mut binding);
    assert_eq!(visit.pick(&binding, 1), Action::Catalog(0));
    assert_eq!(visit.enter(&mut state, &mut binding, 0), Action::CheckWifi);
    (binding, visit, state)
}

#[test]
fn picker_claims_names_before_filtering_and_refreshes_real_subscribers() {
    let mut io = Card::default();
    for dir in [
        b"/.crosspoint/plugins/hidden" as &[u8],
        b"/plugins/hidden",
        b"/plugins/q",
        b"/plugins/a",
        b"/plugins/z",
        b"/plugins/pluginhub",
    ] {
        io.put(dir, b"d")
    }
    io.put(b"/plugins/hidden/device.json", b"{}");
    io.put(b"/plugins/q/device.json", b"{}");
    io.put(b"/plugins/q/.installing", b"x");
    io.put(
        b"/plugins/a/manifest.json",
        br#"{"version":"V1.2.3","title":"Z"}"#,
    );
    io.put(
        b"/plugins/a/device.json",
        br#"{"events":{"reader.open":{}},"title":"Beta"}"#,
    );
    io.put(b"/plugins/a/README.md", b"read");
    io.put(b"/plugins/z/plugin.js", b"");
    io.put(
        b"/plugins/pluginhub/device.json",
        br#"{"browse":{"url":"hub"}}"#,
    );
    let mut host = Binding::new(io, identity());
    let mut visit = Plugins::default();
    let mut s = State::new(PLUGINS, -1, 0);
    host.return_name = b"a".to_vec();
    visit.picker(&mut s, &mut host);
    assert_eq!(s.list.selected, 1);
    assert_eq!(host.entries.len(), 3);
    assert_eq!(host.entries[0].name, b"pluginhub");
    assert_eq!(host.entries[1].version, b"v1.2.3");
    assert_eq!(host.entries[1].title, b"Beta");
    assert_eq!(host.entries[1].events, 1);
    assert_eq!(visit.pick(&host, 1), Action::Readme(1));
    assert!(visit.readme(&mut host, 1, |title, t| title == b"Beta"
        && t.bytes() == b"read"));
    host.io.put(b"/plugins/a/README.md", &[b'a'; 16385]);
    assert!(!visit.readme(&mut host, 1, |_, _| true));
}

#[test]
fn updates_then_details_reopen_each_pass_and_keep_bundle_arrays() {
    let (mut host,mut visit,mut s)=setup(br#"{"browse":{"url":"https://example.invalid/feed","items":"rows","fields":{"id":"id","version":"v"},"page_size":2,"compatibility":{"requires":"caps"}},"download":{"bundle":{"base":"base","files":"files"}}}"#);
    host.io.put(b"/plugins/b", b"d");
    host.io
        .put(b"/plugins/b/manifest.json", br#"{"version":"1.0.0"}"#);
    host.io.reply(200,br#"{"rows":[{"title":"a"},{"title":"bad","caps":"other"},{"title":"b","id":"b","v":"2.0.0","files":["f"],"author":"A","description":"local","details":{"url":"/page","format":"html"}},{"title":"c"}]}"#);
    host.fetch(&mut visit, &mut s).unwrap();
    assert!(host.more && host.rows.len() == 2);
    assert_eq!(host.item_id(0), b"b");
    assert_eq!(host.rows[0].status, Badge::Update);
    s.set_mode(BROWSING);
    let first = host.row(&visit, &s, 0).unwrap();
    assert_eq!(first.label, view::Label::Literal(b"b"));
    assert_eq!(
        first.value,
        Some(view::Label::Key(xp_core::i18n::ids::STR_UPDATE_AVAILABLE))
    );
    assert_eq!(host.activate(&mut visit, &mut s, 0), Action::Details(0));
    assert_eq!(host.rows[0].row.files[0], b"f");
    assert_eq!(
        host.io
            .reads
            .iter()
            .filter(|v| *v == b"/plugins/b/manifest.json")
            .count(),
        3
    );
    assert_eq!(*host.io.trace.reads.borrow(), [0, 1024, 1024, 1].repeat(3));
    host.io.replies.push_back(Reply {
        status: 200,
        data: b"remote".to_vec(),
        check: |r, n, _| {
            n == 24576 && r.headers.is_empty() && r.url == b"https://example.invalid/page"
        },
    });
    let details = host.details(0).unwrap();
    assert!(details.found && details.html && details.description == b"remote");
    assert_eq!(*host.io.trace.reads.borrow(), [0, 1024, 1024, 1].repeat(5));
    host.io.reply(404, b"");
    assert_eq!(host.details(0).unwrap().description, b"local");
    assert_eq!(host.activate(&mut visit, &mut s, 2), Action::Fetch(2));
    host.vars.nav.page = s.page;
    assert!(host.reparse_response());
    assert_eq!(host.rows[0].row.fields[0], b"c");
    assert!(!host.more);
}

#[test]
fn compatible_static_window_counts_shown_rows_and_keeps_partial_results() {
    let (mut h,mut v,mut s)=setup(br#"{"browse":{"url":"feed","items":"rows","compatibility":{"plugin_api_min":"api"},"page_size":1}}"#);
    s.page = 2;
    h.io.reply(
        207,
        br#"{"rows":[{"title":"bad","api":9},{"title":"A"},{"title":"B"},{"title":"C"}]}"#,
    );
    h.fetch(&mut v, &mut s).unwrap();
    assert!(h.more && h.rows[0].row.fields[0] == b"B");
    assert_eq!(*h.io.trace.reads.borrow(), [0, 1024, 1024, 1].repeat(2));
    h.doc.as_mut().unwrap().compatibility = Default::default();
    let mut data = br#"{"rows":[{"title":"A"},{"title":"B"}"#.to_vec();
    data.resize(1024, b' ');
    h.io.put(RESPONSE, &data);
    h.io.fail = Some(1024);
    assert!(!h.reparse_response());
    assert_eq!(h.rows[0].row.fields[0], b"B");
    h.io.fail = None;
    assert!(!h.reparse_response());
}

#[test]
fn xml_history_directory_sort_and_short_read() {
    let (mut h,mut v,mut s)=setup(br#"{"browse":{"url":"https://example.invalid/base/","format":"xml","item":"f","container_element":"dir","fields":{"url":"@u","title":"title"},"resolve_urls":true}}"#);
    let body = br#"<r><f u="a"/><f u="Z"><dir/></f><f u="B"/></r>"#;
    h.io.reply(207, body);
    h.fetch(&mut v, &mut s).unwrap();
    assert_eq!(*h.io.trace.reads.borrow(), [0, 2048, 2048, 1]);
    assert!(h.rows[0].directory && h.rows[1].row.fields[0] == b"a");
    s.set_mode(BROWSING);
    assert_eq!(h.count(&v, &s), 3);
    assert_eq!(
        h.row(&v, &s, 0).unwrap().value,
        Some(view::Label::Literal(b">"))
    );
    assert_eq!(
        h.footer(&v, &s).unwrap()[1],
        Some(xp_core::i18n::ids::STR_OPEN)
    );
    assert_eq!(h.activate(&mut v, &mut s, 1), Action::Download(1));
    assert_eq!(h.activate(&mut v, &mut s, 0), Action::Fetch(1));
    h.io.reply(207, body);
    h.fetch(&mut v, &mut s).unwrap();
    assert_eq!(v.back(&mut s, false), Action::Fetch(1));
    assert!(v.xml_path.bytes() == b"https://example.invalid/base/");
    h.io.fail = Some(body.len());
    assert!(!h.reparse_response());
    assert_eq!(h.rows.len(), 3);
}

#[test]
fn one_rebuilt_retry_per_request_and_no_get_on_return() {
    let (mut h,mut v,mut s)=setup(br#"{"token":{"file":"saved"},"auth":{"type":"password","request":{"url":"grant"}},"browse":{"url":"{token}","items":"rows","page_size":2,"fields":{"id":"id"}},"download":{"url":"file","filename":"file.epub"}}"#);
    h.io.put(b"/plugins/a/saved", br#"{"token":"first"}"#);
    h.io.reply(401, b"");
    h.io.reply(200, br#"{"access_token":"second"}"#);
    h.io.replies.push_back(Reply{status:200,data:br#"{"rows":[{"title":"a"},{"title":"b"},{"title":"c","id":"c"},{"title":"d","id":"d"}]}"#.to_vec(),check:|r,_,_|r.url==b"second"});
    s.page = 2;
    h.fetch(&mut v, &mut s).unwrap();
    s.set_mode(DOWNLOADING);
    h.download_row(&v, &mut s, 1).unwrap();
    assert_eq!(s.list.selected, 1);
    assert_eq!(h.io.requests, 3);
    assert_eq!(h.io.session, Some(false));
    assert_eq!(h.io.files, 1);
    assert_eq!(h.io.events, 1);
    h.io.reply(403, b"");
    h.io.reply(200, br#"{"access_token":"third"}"#);
    h.io.reply(401, b"");
    assert_eq!(h.fetch(&mut v, &mut s), Err(Action::NoToken));
    assert_eq!(h.io.requests, 6);
    assert!(!h.io.exists(RESPONSE));
}

#[test]
fn hub_and_bundle_match_native_fault_matrix() {
    let hub_dir = "/.crosspoint/plugins/pluginhub";
    let mut row = json::Row::default();
    row.fields[2] = b"pluginhub".to_vec();
    row.fields[5] = b"base".to_vec();
    row.files = super::super::FILES
        .iter()
        .map(|s| s.as_bytes().to_vec())
        .collect();
    let mut hash = 0u64;
    for hub in 0..=1 {
        for old in 0..=1 {
            for first in 0..=18 {
                for second in 0..=22 {
                    let mut h = Binding::new(Card::default(), identity());
                    h.io.deny = [first, second];
                    if hub == 0 || old == 1 {
                        h.io.put(b"/.crosspoint", b"d");
                        h.io.put(b"/.crosspoint/plugins", b"d");
                    }
                    if old == 1 {
                        h.io.put(hub_dir.as_bytes(), b"d");
                        for f in &row.files {
                            h.io.put(&join(&[hub_dir.as_bytes(), b"/", f]).unwrap(), b"o")
                        }
                    }
                    let result = if hub == 1 {
                        super::super::install(&mut h)
                    } else {
                        h.doc=Document::parse(br#"{"browse":{"url":"a"},"download":{"dest_dir":"/.crosspoint/plugins"}}"#,b"",&h.vars);
                        h.bundle(&row)
                    };
                    let status = match result {
                        Ok(()) => 0,
                        Err(Failure::File) => 1,
                        Err(Failure::Transfer(..)) => 2,
                        _ => panic!(),
                    };
                    let mut line = format!("{hub} {old} {first} {second} {status} {} ", h.io.ops);
                    for (k, v) in &h.io.fs {
                        write!(
                            line,
                            "{}={},",
                            std::str::from_utf8(k).unwrap(),
                            v[0] as char
                        )
                        .unwrap()
                    }
                    line.push('\n');
                    for byte in line.bytes() {
                        hash = hash.wrapping_mul(31).wrapping_add(byte as u64)
                    }
                }
            }
        }
    }
    // Extracted native installPluginHub and downloadBundle. Includes every
    // staged transfer, swap, marker write/removal and paired cleanup failure.
    assert_eq!(hash, 3555841146988732166);
}

#[test]
fn index_retry_notice_marker_failures_and_uninstall() {
    for deny in 0..=3 {
        let (mut h,mut visit,mut state)=setup(br#"{"browse":{"url":"feed","lists_url":"index","lists_headers":{"X":"{token}"},"lists":[{"title":"fixed"}]},"auth":{"type":"password","request":{"url":"grant"}},"token":{"file":"token"}}"#);
        h.io.put(b"/plugins/a/token", br#"{"token":3}"#);
        h.io.reply(403, b"");
        h.io.reply(200, br#"{"access_token":4}"#);
        h.io.replies.push_back(Reply{status:200,data:br#"{"lists":[{"title":"remote","url":"/feed","notice":{"message":"page {page}","once":true,"id":"info"}}]}"#.to_vec(),
            check:|r,limit,file|limit==WIRE && file.is_none() && r.headers[0].1==b"4"});
        assert_eq!(
            visit.start(&mut state, &mut h, Binding::index),
            Action::Lists
        );
        let notice = h.notice(1).unwrap().unwrap();
        assert!(
            notice.heading == b"remote"
                && notice.message == b"page 1"
                && notice.cancel.is_empty()
                && notice.confirm.is_empty()
        );
        h.io.ops.clear();
        h.io.deny = [deny, 0];
        assert_eq!(h.confirm(&visit, &mut state, 1, false), Action::Stay);
        assert!(h.io.ops.is_empty());
        assert_eq!(h.confirm(&visit, &mut state, 1, true), Action::Start);
        assert_eq!(h.notice(1).unwrap().is_none(), deny == 0);
        assert_eq!(state.current_list, 1);
        h.io.deny = [0, 0];
        visit.picker(&mut state, &mut h);
        let removal = h.removal(&visit, &state, 1).unwrap();
        h.finish_removal(&mut visit, &mut state, removal, false);
        assert!(h.entries.is_empty() && h.io.closed);
    }
}

// fetchBrowseResponse: an XML feed without an item path is refused after
// authorization and before any request; a response that does not parse is
// a parse failure, not a fetch failure.
#[test]
fn empty_xml_item_path_and_unparsable_response() {
    let (mut h, mut v, mut s) = setup(
        br#"{"browse":{"url":"https://example.invalid/","format":"xml","item":"","fields":{"title":"title"}}}"#,
    );
    assert_eq!(h.fetch(&mut v, &mut s), Err(Action::Invalid));
    assert_eq!(h.io.requests, 0);
    let (mut h, mut v, mut s) =
        setup(br#"{"browse":{"url":"https://example.invalid/","items":"rows","fields":{"title":"title"}}}"#);
    h.io.reply(200, b"{\"rows\":[");
    assert_eq!(h.fetch(&mut v, &mut s), Err(Action::Parse));
    assert_eq!(h.io.requests, 1);
}

#[test]
fn index_fallback_and_refusal_preserve_the_prior_response() {
    let (mut h, mut v, mut state) = setup(
        br#"{"browse":{"url":"{query_raw}","lists_url":"index","lists":[{"title":"fixed"}]}}"#,
    );
    h.io.reply(-1, b"");
    assert_eq!(v.start(&mut state, &mut h, Binding::index), Action::List(0));
    h.io.put(RESPONSE, b"previous");
    v.query.assign(&[b' '; 6000]).unwrap();
    assert_eq!(h.fetch(&mut v, &mut state), Err(Action::Error));
    assert!(h.io.exists(RESPONSE) && h.io.requests == 1);
    h.io.reply(-1, b"");
    v.query.clear();
    assert_eq!(h.fetch(&mut v, &mut state), Err(Action::Error));
    assert!(!h.io.exists(RESPONSE) && h.io.requests == 2);
}

#[test]
fn file_retry_freezes_url_and_reparses_on_cancel_or_failure() {
    for status in [200, 401, 0] {
        let (mut h,mut v,mut s)=setup(br#"{"browse":{"url":"feed","items":"rows","fields":{"id":"id"}},"auth":{"type":"password","request":{"url":"grant"}},"token":{"file":"token"},"download":{"url":"https://example.invalid/resolve","url_path":"path","headers":{"X":"{token}"},"sidecar":{"path":"{dest}.meta.json","body":"{id}"}}}"#);
        h.io.put(b"/plugins/a/token", br#"{"token":1}"#);
        h.io.reply(
            200,
            br#"{"rows":[{"title":"A","id":"same"},{"title":"B","id":"same"}]}"#,
        );
        h.fetch(&mut v, &mut s).unwrap();
        h.io.reply(200, br#"{"path":"/file"}"#);
        h.io.file_status.extend([401, status]);
        h.io.reply(200, br#"{"access_token":2}"#);
        s.set_mode(DOWNLOADING);
        s.select(1, false);
        let result = h.download_row(&v, &mut s, 0);
        assert_eq!(
            result,
            match status {
                200 => Ok(()),
                401 => Err(Failure::Transfer(4, 401)),
                _ => Err(Failure::Cancelled),
            }
        );
        assert_eq!(s.list.selected, 1);
        assert_eq!((h.io.files, h.io.requests, h.rows.len()), (2, 3, 2));
        assert_eq!(h.io.exists(b"/A.epub.meta.json"), status == 200);
    }
}

#[test]
fn device_login_restarts_list_selection_only_after_storage_success() {
    for saved in [false, true] {
        let (mut h,mut v,mut state)=setup(br#"{"browse":{"url":"feed","lists":[{"title":"fixed"}]},"token":{"file":"token","path":"saved.key"},"auth":{"request":{"url":"begin"},"poll":{"url":"poll"}}}"#);
        assert_eq!(
            v.start(&mut state, &mut h, Binding::index),
            Action::Authenticate
        );
        h.io.reply(200, br#"{"user_code":"a","device_code":"b"}"#);
        let mut challenge = h.begin_login(&mut state, || 1).unwrap();
        assert_eq!(state.auth_next_poll_ms, 5001);
        h.io.reply(200, br#"{"access_token":"new"}"#);
        if !saved {
            h.io.deny = [h.io.ops.len() + 1, 0]
        }
        let result = h.poll_login(&mut v, &mut state, &mut challenge, || 5001);
        assert_eq!(state.auth_next_poll_ms, 10001);
        if saved {
            assert_eq!(result, Ok(Action::List(0)));
            assert!(h.vars.credentials.token == b"new")
        } else {
            assert_eq!(result, Err(AuthFailure::Authentication));
            assert!(h.vars.credentials.token.is_empty())
        }
        assert_eq!(h.io.requests, 2);
    }
}

#[test]
fn sized_server_page_counts_filtered_rows_and_stops_at_the_limit() {
    let (mut h,mut v,mut s)=setup(br#"{"browse":{"url":"{page}","headers":{"L":"{limit}"},"items":"rows","page_size":2,"compatibility":{"firmware_family":"family"}}}"#);
    s.page = 2;
    h.io.replies.push_back(Reply {
        status: 200,
        data: br#"{"rows":[{"title":"ignore","family":"other"},{"title":"visible"}]}"#.to_vec(),
        check: |r, _, _| r.url == b"2" && r.headers[0].1 == b"2",
    });
    h.fetch(&mut v, &mut s).unwrap();
    assert!(h.more && h.rows.len() == 1 && h.rows[0].row.fields[0] == b"visible");
}
