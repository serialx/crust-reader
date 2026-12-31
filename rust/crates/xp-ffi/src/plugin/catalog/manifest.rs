//! Decode only the fields used by the catalog, from the same bounded slice
//! views as the plugin policy. Missing and explicit null differ for requires.
#![forbid(unsafe_code)]
use super::*;

/// A string member, or `default` for another kind. Err(true) when it
/// cannot be allocated.
pub fn decoded(v: Value, default: &[u8]) -> Result<Bytes, bool> {
    if v.kind == Kind::String {
        device_code::variant(v).map_err(|f| f == Failure::Allocation)
    } else {
        join(&[default]).ok_or(true)
    }
}
impl ContextVars<'_> {
    /// `decoded`, noting an allocation failure.
    fn text(&self, v: Value, default: &[u8]) -> Option<Bytes> {
        decoded(v, default)
            .map_err(|memory| self.memory.set(self.memory.get() | memory))
            .ok()
    }
    fn field(&self, v: Value, key: &[u8]) -> Option<Bytes> {
        self.text(v.member(key), b"")
    }
    /// A device-code decode, noting an allocation failure.
    fn device<T>(&self, r: Result<T, Failure>) -> Option<T> {
        r.map_err(|f| {
            self.memory
                .set(self.memory.get() | (f == Failure::Allocation))
        })
        .ok()
    }
}

fn headers(c: &ContextVars, v: Value) -> Option<Fields> {
    let mut out = Fields::new();
    v.unique_members(|k, v| {
        c.reserve(out.try_reserve(1)).ok_or(Error::Sink)?;
        out.push((
            c.join(&[c_prefix(&k.decoded()?)]).ok_or(Error::Sink)?,
            c.text(v, b"").ok_or(Error::Sink)?,
        ));
        Ok(())
    })
    .ok()?;
    Some(out)
}
fn spec(c: &ContextVars, v: Value, method: &[u8]) -> Option<Spec> {
    Some(Spec {
        url: c.field(v, b"url")?,
        method: c.text(v.member(b"method"), method)?,
        body: c.field(v, b"body")?,
        headers: headers(c, v.member(b"headers"))?,
    })
}

fn csv(value: &[u8]) -> impl Iterator<Item = &[u8]> {
    value.split(|&c| c == b',').map(|mut s| {
        while matches!(s.first(), Some(b' ' | b'\t')) {
            s = &s[1..]
        }
        while matches!(s.last(), Some(b' ' | b'\t')) {
            s = &s[..s.len() - 1]
        }
        s
    })
}
impl Identity<'_> {
    pub fn compatible(&self, family: &[u8], minimum: &[u8], requires: &[u8]) -> bool {
        let api = || {
            let start = minimum
                .iter()
                .position(|b| !matches!(b, b' ' | 9..=13))
                .unwrap_or(minimum.len());
            core::str::from_utf8(&minimum[start..])
                .ok()?
                .parse::<i32>()
                .ok()
        };
        (family.is_empty() || csv(family).any(|f| f == self.family))
            && (minimum.is_empty() || api().is_some_and(|n| (0..=self.api).contains(&n)))
            && (requires.is_empty()
                || csv(requires).all(|r| !r.is_empty() && csv(self.capabilities).any(|c| r == c)))
    }
}
impl ContextVars<'_> {
    fn supports(&self, v: Value) -> bool {
        v.bytes.is_empty()
            || (v.kind == Kind::Array
                && v.elements().enumerate().all(|(i, c)| {
                    i < 32
                        && self.text(c, b"").is_some_and(|cap| {
                            !cap.is_empty() && csv(self.identity.capabilities).any(|k| k == cap)
                        })
                }))
    }
}

pub struct List {
    pub title: Bytes,
    pub url: Bytes,
    pub id: Bytes,
    pub body: Bytes,
    pub notice_id: Bytes,
    pub heading: Bytes,
    pub message: Bytes,
    pub confirm: Bytes,
    pub cancel: Bytes,
}
fn lists(c: &ContextVars, array: Value, mapping: Option<&[Bytes; 4]>) -> Option<Vec<List>> {
    let mut out = Vec::new();
    for row in array.elements() {
        if mapping.is_some() && out.len() == 64 {
            break;
        }
        let value =
            |i: usize, k: &[u8]| mapping.map_or_else(|| row.member(k), |m| resolve(row, &m[i]));
        if !c.supports(value(3, b"requires")) {
            continue;
        }
        let get = |i, k| {
            if mapping.is_some() || i == 2 {
                c.device(device_code::variant(value(i, k)))
            } else {
                c.text(value(i, k), b"")
            }
        };
        let title = get(0, b"title")?;
        let url = get(1, b"url")?;
        let id = get(2, b"id")?;
        if title.is_empty() || (mapping.is_some() && url.is_empty() && id.is_empty()) {
            continue;
        }
        let n = row.member(b"notice");
        let mut notice_id = c.field(n, b"id")?;
        if n.member(b"once").kind != Kind::Bool(true)
            || notice_id.len() > 64
            || !notice_id
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(b))
        {
            notice_id.clear()
        }
        c.reserve(out.try_reserve(1))?;
        out.push(List {
            title,
            url,
            id,
            body: c.field(row, b"body")?,
            notice_id,
            heading: c.field(n, b"title")?,
            message: c.field(n, b"message")?,
            confirm: c.field(n, b"confirm")?,
            cancel: c.field(n, b"cancel")?,
        });
    }
    Some(out)
}

pub struct Document {
    pub token_file: Bytes,
    pub token_path: Bytes,
    pub config_file: Bytes,
    pub browse: Spec,
    pub index: Spec,
    pub search: Spec,
    pub download: Spec,
    pub auth: Spec,
    pub poll: Spec,
    pub password: bool,
    pub device_code: bool,
    pub paths: Paths,
    pub grant_path: Bytes,
    pub lists: Vec<List>,
    pub fixed: usize,
    pub list_origin: Bytes,
    pub list_items: Bytes,
    pub mapping: [Bytes; 4],
    pub items: Bytes,
    pub fields: [Bytes; 6],
    pub compatibility: [Bytes; 3],
    pub details: [Bytes; 5],
    pub page_size: usize,
    pub xml: bool,
    pub item: Bytes,
    pub container: Bytes,
    pub extensions: Vec<Bytes>,
    pub skip_self: bool,
    pub resolve_urls: bool,
    pub url_path: Bytes,
    pub user: Bytes,
    pub pass: Bytes,
    pub dest: Bytes,
    pub filename: Bytes,
    pub files: Bytes,
    pub subdir: Bytes,
    pub sidecar_path: Bytes,
    pub sidecar_body: Bytes,
}

impl Document {
    pub fn parse(raw: &[u8], dir: &[u8], c: &ContextVars) -> Option<Self> {
        if raw.len() > 8192 {
            return None;
        }
        let doc = Value::parse(raw, MAX_DEPTH).ok()?;
        let path = |v: Value| {
            let p = c.text(v, b"")?;
            if matches!(p.as_slice(), [first, ..] if *first != b'/') {
                c.join(&[dir, b"/", &p])
            } else {
                Some(p)
            }
        };
        let token = doc.member(b"token");
        let b = doc.member(b"browse");
        let browse = spec(c, b, b"GET")?;
        if browse.url.is_empty() {
            return None;
        }
        let xml = c.field(b, b"format")? == b"xml";
        let f = b.member(b"fields");
        let compat = b.member(b"compatibility");
        let l = b.member(b"lists_fields");
        let fixed = lists(c, b.member(b"lists"), None)?;
        let dl = doc.member(b"download");
        let bundle = dl.member(b"bundle");
        let sidecar = dl.member(b"sidecar");
        let dest = path(dl.member(b"dest_dir"))?;
        if !dest.is_empty() && !c.allowed(&dest) {
            return None;
        }
        let mut download = spec(c, dl, b"GET")?;
        if xml && download.url.is_empty() {
            download.url = c.join(&[b"{url}"])?
        }
        let mut extensions = Vec::new();
        for ext in b
            .member(b"extensions")
            .elements()
            .filter(|v| v.kind == Kind::String)
        {
            c.reserve(extensions.try_reserve(1))?;
            extensions.push(c.text(ext, b"")?);
        }
        let author = c.field(f, b"author")?;
        let version = c.field(f, b"version")?;
        let mapped = |key: &[u8], default: &[u8]| {
            let s = c.field(f, key)?;
            if !version.is_empty() && s.is_empty() {
                c.join(&[default])
            } else {
                Some(s)
            }
        };
        let description = mapped(b"description", b"description")?;
        let mut by = c.field(f, b"detail_author")?;
        if by.is_empty() {
            by = c.join(&[&author])?
        }
        if !version.is_empty() && (by.is_empty() || by == description) {
            by = c.join(&[b"author"])?
        }
        let details = [
            by,
            description,
            mapped(b"repository", b"repository")?,
            mapped(b"details_url", b"details.url")?,
            mapped(b"details_format", b"details.format")?,
        ];
        let a = doc.member(b"auth");
        let kind = c.text(a.member(b"type"), b"device_code")?;
        let auth = spec(c, a.member(b"request"), b"POST")?;
        let poll = spec(c, a.member(b"poll"), b"POST")?;
        Some(Self {
            token_file: path(token.member(b"file"))?,
            token_path: c.text(token.member(b"path"), b"token")?,
            config_file: path(doc.member(b"config").member(b"file"))?,
            password: kind == b"password" && !auth.url.is_empty(),
            device_code: kind == b"device_code" && !auth.url.is_empty() && !poll.url.is_empty(),
            paths: c.device(Paths::read(a))?,
            grant_path: c.text(a.member(b"token_path"), b"access_token")?,
            auth,
            poll,
            browse,
            download,
            index: Spec {
                url: c.field(b, b"lists_url")?,
                method: c.join(&[b"GET"])?,
                headers: headers(c, b.member(b"lists_headers"))?,
                ..Spec::default()
            },
            search: Spec {
                url: c.field(b.member(b"search"), b"url")?,
                body: c.field(b.member(b"search"), b"body")?,
                ..Spec::default()
            },
            fixed: fixed.len(),
            lists: fixed,
            list_origin: Bytes::new(),
            list_items: c.text(b.member(b"lists_items"), b"lists")?,
            mapping: [
                c.text(l.member(b"title"), b"title")?,
                c.text(l.member(b"url"), b"url")?,
                c.text(l.member(b"id"), b"id")?,
                c.text(l.member(b"requires"), b"requires")?,
            ],
            items: c.field(b, b"items")?,
            fields: [
                c.text(f.member(b"title"), if xml { b"" } else { b"title" })?,
                author,
                c.field(f, b"id")?,
                c.field(f, b"url")?,
                version,
                c.field(bundle, b"base")?,
            ],
            compatibility: [
                c.field(compat, b"firmware_family")?,
                c.field(compat, b"plugin_api_min")?,
                c.field(compat, b"requires")?,
            ],
            details,
            page_size: b
                .member(b"page_size")
                .integer()
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(8)
                .clamp(1, 16) as usize,
            xml,
            item: c.field(b, b"item")?,
            container: c.field(b, b"container_element")?,
            extensions,
            skip_self: b.member(b"skip_self").kind == Kind::Bool(true),
            resolve_urls: b.member(b"resolve_urls").kind == Kind::Bool(true),
            url_path: c.field(dl, b"url_path")?,
            user: c.field(dl, b"username")?,
            pass: c.field(dl, b"password")?,
            dest,
            filename: c.text(dl.member(b"filename"), b"{title}.epub")?,
            files: c.field(bundle, b"files")?,
            subdir: c.text(bundle.member(b"subdir"), b"{id}")?,
            sidecar_path: c.field(sidecar, b"path")?,
            sidecar_body: c.field(sidecar, b"body")?,
        })
    }
    pub fn update_lists(&mut self, raw: &[u8], url: &[u8], c: &ContextVars) -> Option<usize> {
        if raw.len() > WIRE {
            return None;
        }
        let array = resolve(Value::parse(raw, MAX_DEPTH).ok()?, &self.list_items);
        if array.elements().next().is_none() {
            return None;
        }
        let rows = lists(c, array, Some(&self.mapping))?;
        let prefix = if rows.iter().any(|l| rooted(&l.url)) {
            origin(url)
        } else {
            b""
        };
        self.list_origin = c.join(&[prefix])?;
        self.lists.truncate(self.fixed);
        c.reserve(self.lists.try_reserve_exact(rows.len()))?;
        self.lists.extend(rows);
        (self.lists.len() > self.fixed).then_some(self.lists.len())
    }
}
