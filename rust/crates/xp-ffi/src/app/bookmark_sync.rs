//! Bookmark replication. Only the final atomic replacement publishes a merged page set.
extern crate alloc;
use super::bookmarks::{
    decode,
    persistence::{prepare, Prepared},
    with_state, Error, Record,
};
use super::resources::Text;
use crate::{
    app::{abi::Text as Span, epub::text::sanitize_summary, session_log::Output},
    json::Value,
    saved_json,
};
use alloc::vec::Vec;
use core::{ffi::c_void, fmt::Write};
use xp_core::json::reader::Kind;

type Id = [u8; 16];
type Digest = unsafe extern "C" fn(Span, *mut u8) -> bool;
fn digest(hash: Digest, path: &[u8]) -> Option<Id> {
    let mut id = [0; 16];
    unsafe { hash(Span::from_bytes(path), id.as_mut_ptr()) }.then_some(id)
}
fn parse_id(value: Value<'_>) -> Option<Id> {
    let raw = value.decoded().ok()?;
    if !raw.iter().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f')) {
        return None;
    }
    raw.as_ref().try_into().ok()
}
fn root(bytes: &[u8]) -> Option<Value<'_>> {
    if bytes.len() > 50000 {
        return None;
    }
    let root = saved_json::parse(bytes, saved_json::BOOKMARKS).ok()?;
    if root.member(b"bookmarks").kind != Kind::Array
        || root
            .members()
            .any(|(key, _)| !matches!(key.bytes, br#""bookmarks""# | br#""acct""# | br#""del""#))
        || !matches!(root.member(b"del").kind, Kind::Null | Kind::Array)
        || !matches!(root.member(b"acct").kind, Kind::Null | Kind::String)
    {
        return None;
    }
    for item in root.member(b"bookmarks").elements() {
        if item.member(b"xpath").kind != Kind::String
            || item.members().any(|(k, _)| {
                !matches!(
                    k.bytes,
                    br#""xpath""#
                        | br#""summary""#
                        | br#""name""#
                        | br#""percentage""#
                        | br#""si""#
                        | br#""pc""#
                        | br#""pp""#
                        | br#""vo""#
                        | br#""sy""#
                )
            })
        {
            return None;
        }
    }
    Some(root)
}
fn flags(n: usize) -> Result<Vec<bool>, Error> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| Error::Allocation)?;
    v.resize(n, false);
    Ok(v)
}

// A local rename clears sy. The preceding on-card account owns all pending tombstones.
pub fn edit<N: AsRef<[u8]>>(
    previous: &[u8],
    rows: &[Record<N>],
    hash: Digest,
) -> Result<Prepared, Error> {
    let root = root(previous).ok_or(Error::InvalidInput)?;
    let account = root.member(b"acct");
    if account.kind == Kind::Null {
        return prepare(rows);
    }
    let account = account.decoded().map_err(|_| Error::InvalidInput)?;
    let mut deleted = Vec::new();
    let mut synced = flags(rows.len())?;
    for id in root.member(b"del").elements() {
        deleted.try_reserve(1).map_err(|_| Error::Allocation)?;
        deleted.push(parse_id(id).ok_or(Error::InvalidInput)?);
    }
    for old in root.member(b"bookmarks").elements() {
        let path = old
            .member(b"xpath")
            .decoded()
            .map_err(|_| Error::InvalidInput)?;
        if let Some(index) = rows.iter().position(|r| r.xpath.bytes() == path.as_ref()) {
            let name = old.member(b"name");
            let same = if name.kind == Kind::Null {
                rows[index].name.as_ref().is_empty()
            } else {
                name.decoded().map_err(|_| Error::InvalidInput)?.as_ref()
                    == rows[index].name.as_ref()
            };
            synced[index] = same && old.member(b"sy").kind == Kind::Bool(true);
        } else if !path.is_empty() && !account.is_empty() {
            deleted.try_reserve(1).map_err(|_| Error::Allocation)?;
            deleted.push(digest(hash, &path).ok_or(Error::InvalidInput)?);
        }
    }
    Ok(Prepared {
        bytes: with_state(rows, &synced, &account, &deleted)?,
        count: rows.len(),
    })
}

#[repr(C)]
pub struct Ports {
    pub(super) ctx: *mut c_void,
    pub(super) hash: Digest,
    pub(super) transfer: unsafe extern "C" fn(*mut c_void, u64, usize) -> usize,
    pub(super) save: unsafe extern "C" fn(*mut c_void, Span) -> bool,
}

struct List {
    rows: Vec<Record<Text>>,
    ids: Vec<Id>,
    synced: Vec<bool>,
}
impl List {
    fn load(root: Value<'_>, same: bool, hash: Digest) -> Option<Self> {
        let rows = decode::<Text>(root.bytes).ok()?;
        let mut ids = Vec::new();
        ids.try_reserve_exact(rows.len()).ok()?;
        let mut synced = flags(rows.len()).ok()?;
        for (i, item) in root.member(b"bookmarks").elements().enumerate() {
            ids.push(digest(hash, rows[i].xpath.bytes())?);
            synced[i] = same && item.member(b"sy").kind == Kind::Bool(true);
        }
        Some(Self { rows, ids, synced })
    }
    fn item(&self, index: usize, w: &mut Output<'_>) -> core::fmt::Result {
        let row = &self.rows[index];
        w.put(br#"{"id":"#)?;
        w.string(&self.ids[index])?;
        w.put(br#","xpath":"#)?;
        w.string(row.xpath.bytes())?;
        w.put(br#","percentage":"#)?;
        let pct = if row.percentage.is_finite() {
            row.percentage.clamp(0., 1.)
        } else {
            0.
        };
        w.put(xp_core::json::number::float(pct, &mut [0; 32]))?;
        w.put(br#","summary":"#)?;
        let mut summary = [0; 72];
        let len = sanitize_summary(row.summary.bytes(), &mut summary);
        w.string(&summary[..len])?;
        write!(
            w,
            ",\"si\":{},\"pc\":{},\"pp\":{},\"name\":",
            row.spine, row.page_count, row.page
        )?;
        w.string(row.name.bytes())?;
        if let Some(offset) = row.visible_offset {
            write!(w, ",\"vo\":{offset}")?;
        }
        w.put(b"}")
    }
    fn apply(&mut self, item: Value<'_>, hash: Digest) -> Option<bool> {
        let Some(id) = parse_id(item.member(b"id")) else {
            return Some(false);
        };
        let index = self.ids.iter().position(|v| *v == id);
        if item.member(b"deleted").uint().unwrap_or(0) != 0 {
            let Some(i) = index else {
                return Some(false);
            };
            self.ids.remove(i);
            self.rows.remove(i);
            self.synced.remove(i);
            return Some(true);
        }
        let name = item
            .member(b"name")
            .decoded()
            .ok()
            .filter(|n| n.len() <= 128);
        let offset = item
            .member(b"vo")
            .uint()
            .and_then(|n| u32::try_from(n).ok());
        if let Some(i) = index {
            let row = &mut self.rows[i];
            if let Some(name) = name {
                row.name.assign(&name).ok()?;
            }
            row.visible_offset = row.visible_offset.or(offset);
            self.synced[i] = true;
            return Some(true);
        }
        let Ok(path) = item.member(b"xpath").decoded() else {
            return Some(false);
        };
        let pct = item.member(b"percentage");
        if path.is_empty()
            || path.len() > 512
            || pct.kind != Kind::Number
            || digest(hash, &path)? != id
            || self.rows.len() >= 128
        {
            return Some(false);
        }
        let used: usize = self
            .rows
            .iter()
            .map(|r| r.xpath.bytes().len() + r.summary.bytes().len() + r.name.bytes().len() + 120)
            .sum();
        if used + path.len() + 400 > 24576 {
            return Some(false);
        }
        let field = |key| {
            item.member(key)
                .uint()
                .and_then(|n| u16::try_from(n).ok())
                .unwrap_or(0)
        };
        let mut summary = [0; 72];
        let len = sanitize_summary(
            &item.member(b"summary").decoded().unwrap_or_default(),
            &mut summary,
        );
        let row = Record {
            xpath: Text::copy(&path).ok()?,
            summary: Text::copy(&summary[..len]).ok()?,
            name: Text::copy(&name.unwrap_or_default()).ok()?,
            percentage: pct.coerced_number()?.percentage().clamp(0., 1.),
            spine: field(b"si"),
            page_count: field(b"pc"),
            page: field(b"pp"),
            visible_offset: offset,
        };
        self.rows.try_reserve(1).ok()?;
        self.ids.try_reserve(1).ok()?;
        self.synced.try_reserve(1).ok()?;
        self.rows.insert(0, row);
        self.ids.insert(0, id);
        self.synced.insert(0, true);
        Some(true)
    }
}

const PAGE: usize = 10;

// SyncRequest owns the scratch. A mutable slice exists only while encoding,
// and a response borrows the scratch until the next transfer.
struct Scratch {
    data: *mut u8,
    capacity: usize,
}
impl Scratch {
    fn output(&mut self) -> Output<'_> {
        Output {
            bytes: unsafe { core::slice::from_raw_parts_mut(self.data, self.capacity) },
            used: 0,
        }
    }
}
fn request<'a>(
    ports: &Ports,
    buffer: &'a mut Scratch,
    cursor: u64,
    size: usize,
) -> Option<Value<'a>> {
    let n = unsafe { (ports.transfer)(ports.ctx, cursor, size) };
    if n == 0 || n >= buffer.capacity {
        return None;
    }
    Value::parse(unsafe { core::slice::from_raw_parts(buffer.data, n) }, 4).ok()
}

fn send(ports: &Ports, buffer: &mut Scratch, size: usize, count: usize) -> Option<()> {
    let response = request(ports, buffer, 0, size)?;
    (response.member(b"accepted").uint()? == count as u64).then_some(())
}

fn run(ports: &Ports, previous: &[u8], account: &[u8], buffer: &mut Scratch) -> Option<()> {
    let root = root(previous)?;
    let same = match root.member(b"acct").kind {
        Kind::Null => false,
        _ => root.member(b"acct").decoded().ok()?.as_ref() == account,
    };
    let mut list = List::load(root, same, ports.hash)?;
    let mut changed = !same && !list.rows.is_empty();
    if same {
        let mut deleted = root.member(b"del").elements().peekable();
        while deleted.peek().is_some() {
            let mut w = buffer.output();
            w.put(br#"{"items":["#).ok()?;
            let mut count = 0;
            for item in deleted.by_ref().take(PAGE) {
                if count > 0 {
                    w.put(b",").ok()?;
                }
                w.put(br#"{"id":"#).ok()?;
                w.string(&parse_id(item)?).ok()?;
                w.put(br#","deleted":1}"#).ok()?;
                count += 1;
            }
            w.put(b"]}").ok()?;
            let used = w.used;
            send(ports, buffer, used, count)?;
            changed = true;
        }
    }
    let mut next = 0;
    while next < list.rows.len() {
        let mut w = buffer.output();
        w.put(br#"{"items":["#).ok()?;
        let mut count = 0;
        while next < list.rows.len() && count < PAGE {
            let i = next;
            next += 1;
            if list.synced[i] || !(1..=512).contains(&list.rows[i].xpath.bytes().len()) {
                continue;
            }
            if count > 0 {
                w.put(b",").ok()?;
            }
            list.item(i, &mut w).ok()?;
            list.synced[i] = true;
            count += 1;
        }
        if count == 0 {
            break;
        }
        w.put(b"]}").ok()?;
        let used = w.used;
        send(ports, buffer, used, count)?;
        changed = true;
    }
    let mut cursor = 0;
    loop {
        let page = request(ports, buffer, cursor, 0)?;
        let next = page.member(b"cursor").uint()?;
        let Kind::Bool(more) = page.member(b"more").kind else {
            return None;
        };
        let items = page.member(b"items");
        let n = items.elements().count();
        if items.kind != Kind::Array
            || n > PAGE
            || next < cursor
            || (n > 0 && next == cursor)
            || (more && n == 0)
        {
            return None;
        }
        for item in items.elements() {
            changed |= list.apply(item, ports.hash)?;
        }
        if !more {
            break;
        }
        cursor = next;
    }
    if changed {
        let bytes = with_state(&list.rows, &list.synced, account, &[]).ok()?;
        if !unsafe { (ports.save)(ports.ctx, Span::from_bytes(&bytes)) } {
            return None;
        }
    }
    Some(())
}

// The callback borrows the supplied scratch only during transfer. No record borrows it.
#[no_mangle]
pub unsafe extern "C" fn xp_bookmark_sync(
    ports: &Ports,
    previous: Span,
    account: Span,
    buffer: *mut u8,
    size: usize,
) -> bool {
    let (Some(input), Some(key)) = (previous.bytes(), account.bytes()) else {
        return false;
    };
    if buffer.is_null() || key.is_empty() {
        return false;
    }
    run(
        ports,
        input,
        key,
        &mut Scratch {
            data: buffer,
            capacity: size,
        },
    )
    .is_some()
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_bookmark_edit(ports: &Ports, previous: Span, current: Span) -> bool {
    let Ok(rows) = decode::<Text>(current.bytes().unwrap_or_default()) else {
        return false;
    };
    let Ok(update) = edit(previous.bytes().unwrap_or_default(), &rows, ports.hash) else {
        return false;
    };
    (ports.save)(ports.ctx, Span::from_bytes(&update.bytes))
}
