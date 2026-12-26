//! One subscriber owns the parsed templates, settings and latest token.
//! Only a completed line may hand a message back to the popup loop.
#![forbid(unsafe_code)]
use super::{
    bytes::Bytes,
    drain::{self, Budget},
    *,
};
use crate::{
    library::builder,
    web_jobs::paths::{plugin_path_candidate, sensitive},
};
use xp_core::json::reader::MAX_DEPTH;
type Fields = Vec<(Bytes, Bytes)>;

#[derive(Default)]
struct Request {
    method: Bytes,
    url: Bytes,
    body: Bytes,
    headers: Fields,
}
impl Request {
    fn parse(node: Value, default: &[u8]) -> Result<Self, Error> {
        let mut headers = Vec::new();
        let values = node.member(b"headers");
        headers
            .try_reserve_exact(values.count_entries())
            .map_err(|_| Error::Sink)?;
        values.unique_members(|key, value| {
            headers.try_reserve(1).map_err(|_| Error::Sink)?;
            headers.push((Bytes::field(key, b"")?, Bytes::field(value, b"")?));
            Ok(())
        })?;
        Ok(Self {
            method: Bytes::field(node.member(b"method"), default)?,
            url: Bytes::field(node.member(b"url"), b"")?,
            body: Bytes::field(node.member(b"body"), b"")?,
            headers,
        })
    }
}
struct Handler {
    event: i32,
    request: Request,
    dest: Bytes,
    toast: Bytes,
}
#[derive(Default)]
pub(super) struct Outbox {
    token_file: Bytes,
    token_path: Bytes,
    token: Bytes,
    config_file: Bytes,
    config: Fields,
    grant: Request,
    grant_path: Bytes,
    password: bool,
    handlers: Vec<Handler>,
}

fn allowed(path: &Bytes, manifest: bool) -> Result<bool, Error> {
    if path.is_empty() {
        return Ok(false);
    }
    if plugin_path_candidate(path) {
        let prefix = c_prefix(path);
        let mut scratch = Vec::new();
        scratch
            .try_reserve_exact(prefix.len() + 1)
            .map_err(|_| Error::Sink)?;
        scratch.resize(prefix.len() + 1, 0);
        if !sensitive(prefix, &mut scratch) {
            return Ok(true);
        }
    }
    drain::denied(path, manifest);
    Ok(false)
}

fn fields(path: &Bytes, metadata: bool) -> Result<Fields, Error> {
    let mut pairs = Vec::new();
    if allowed(path, true)? {
        drain::read(path, 2048, |raw| {
            let doc = if metadata {
                sidecar::parse(raw)
            } else {
                Value::parse(raw, MAX_DEPTH)
            };
            if let Ok(doc) = doc {
                pairs
                    .try_reserve_exact(doc.count_entries())
                    .map_err(|_| Error::Sink)?;
                for (k, v) in doc.legacy_pairs() {
                    let key = Bytes::variant(k)?;
                    let prefix: &[u8] = if metadata { b"{meta." } else { b"{cfg." };
                    pairs.try_reserve(1).map_err(|_| Error::Sink)?;
                    pairs.push((Bytes::join(&[prefix, &key, b"}"])?, Bytes::variant(v)?));
                }
            }
            Ok(())
        })
        .transpose()?;
    }
    Ok(pairs)
}

impl Outbox {
    #[inline(never)]
    pub fn open(&mut self, dir: &[u8]) -> Result<bool, Error> {
        let path = Bytes::join(&[dir, b"/device.json"])?;
        drain::read(&path, 8192, |raw| {
            self.parse(dir, Value::parse(raw, MAX_DEPTH)?)
        })
        .ok_or(Error::Syntax)??;
        drop(path);
        if self.handlers.is_empty() {
            return Ok(false);
        }
        if allowed(&self.token_file, true)? {
            drain::read(&self.token_file, 2048, |raw| {
                if let Ok(root) = legacy::parse(raw, true) {
                    self.token = Bytes::variant(resolve(root, &self.token_path))?;
                }
                Ok(())
            })
            .transpose()?;
        }
        self.config = fields(&self.config_file, false)?;
        Ok(true)
    }
    fn parse(&mut self, dir: &[u8], root: Value) -> Result<(), Error> {
        let file = |v: Value| {
            let path = text_or(v, b"")?;
            let path = c_prefix(&path);
            if path.is_empty() || path.starts_with(b"/") {
                Bytes::join(&[path])
            } else {
                Bytes::join(&[dir, b"/", path])
            }
        };
        let token = root.member(b"token");
        self.token_file = file(token.member(b"file"))?;
        self.token_path = Bytes::field(token.member(b"path"), b"token")?;
        self.config_file = file(root.member(b"config").member(b"file"))?;
        let auth = root.member(b"auth");
        self.password = c_prefix(&text_or(auth.member(b"type"), b"")?) == b"password";
        self.grant = Request::parse(auth.member(b"request"), b"POST")?;
        self.grant_path = Bytes::field(auth.member(b"token_path"), b"access_token")?;
        self.handlers
            .try_reserve_exact(2)
            .map_err(|_| Error::Sink)?;
        root.member(b"events").unique_members(|key, node| {
            let event = event_id(c_prefix(&key.decoded()?));
            if event < 0 {
                return Ok(());
            }
            let dl = node.member(b"download");
            let (request, dest) = if dl.member(b"url").kind == Kind::String {
                let req = Request::parse(dl, b"GET")?;
                let dest = Bytes::field(dl.member(b"dest"), b"")?;
                if dest.is_empty() {
                    return Ok(());
                }
                (req, dest)
            } else {
                (
                    Request::parse(node.member(b"request"), b"POST")?,
                    Bytes::default(),
                )
            };
            let toast = Bytes::field(node.member(b"toast"), b"")?;
            if !request.url.is_empty() {
                self.handlers.try_reserve(1).map_err(|_| Error::Sink)?;
                self.handlers.push(Handler {
                    event,
                    request,
                    dest,
                    toast,
                });
            }
            Ok(())
        })
    }
    fn save_token(&self, value: &[u8]) -> Result<(), Error> {
        if allowed(&self.token_file, true)? {
            let mut bytes = Vec::new();
            let mut oom = false;
            let result = token_bytes(&self.token_path, value, &mut |p| {
                if p.len() > 2048 - bytes.len() {
                    return Err(());
                }
                bytes.try_reserve(p.len()).map_err(|_| oom = true)?;
                bytes.extend_from_slice(p);
                Ok(())
            });
            if oom {
                return Err(Error::Sink);
            }
            if result.is_ok() {
                drain::write(&self.token_file, &bytes);
            }
        }
        Ok(())
    }
    #[inline(never)]
    pub fn deliver(
        &mut self,
        raw: &[u8],
        budget: &mut Budget,
        display: bool,
    ) -> Result<Option<Bytes>, Error> {
        let Ok(doc) = legacy::parse(raw, false) else {
            return Ok(None);
        };
        let id = event_id(&Bytes::variant(doc.member(b"e"))?);
        let Some(handler) = self.handlers.iter().find(|h| h.event == id) else {
            return Ok(None);
        };
        let vars = doc.member(b"vars");
        let mut meta = Vec::new();
        for name in [b"book", b"path"] {
            let mut path = Bytes::variant(vars.member(name))?;
            if !path.is_empty() {
                path.push(b".meta.json")?;
                meta = fields(&path, true)?;
                break;
            }
        }
        let line = Line {
            vars,
            meta,
            config: &self.config,
            id: Bytes::variant(doc.member(b"id"))?,
            timestamp: Bytes::number(doc.member(b"ts").integer().unwrap_or(0))?,
        };
        let mut status = line.request(handler, &self.token, budget)?;
        if matches!(status, 401 | 403) && self.password && !self.grant.url.is_empty() {
            budget.begin()?;
            let mut minted = Bytes::default();
            let result = drain::with_exchange(self.grant.headers.len(), |exchange| {
                line.headers(exchange, &self.grant, &self.token)?;
                line.send(
                    &self.grant,
                    exchange,
                    &self.token,
                    budget,
                    None,
                    Some((&self.grant_path, &mut minted)),
                )
            })?;
            if result >= 0 && !minted.is_empty() {
                self.save_token(&minted)?;
                self.token = minted;
                status = line.request(handler, &self.token, budget)?;
            }
        }
        if !(200..300).contains(&status) {
            return Err(Error::Sink);
        }
        if display && !handler.toast.is_empty() {
            return Ok(Some(line.expand(&handler.toast, &self.token)?));
        }
        Ok(None)
    }
}
struct Line<'a> {
    vars: Value<'a>,
    meta: Fields,
    config: &'a Fields,
    id: Bytes,
    timestamp: Bytes,
}
impl Line<'_> {
    fn expand(&self, template: &Bytes, token: &Bytes) -> Result<Bytes, Error> {
        let mut out = Bytes::join(&[template])?;
        out.substitute(b"{token}", token)?;
        for (key, value) in self.config.iter().chain(&self.meta) {
            out.substitute(key, value)?;
        }
        out.substitute(
            b"{event.ts}",
            &self.timestamp[..self.timestamp.len().min(15)],
        )?;
        out.substitute(b"{event.id}", &self.id)?;
        for (key, value) in self.vars.legacy_pairs() {
            let pattern = Bytes::join(&[b"{event.", &Bytes::variant(key)?, b"}"])?;
            out.substitute(&pattern, &Bytes::variant(value)?)?;
        }
        Ok(out)
    }
    fn headers(
        &self,
        exchange: &mut drain::Exchange,
        req: &Request,
        token: &Bytes,
    ) -> Result<(), Error> {
        for (k, v) in &req.headers {
            exchange.header(k, &self.expand(v, token)?);
        }
        Ok(())
    }
    fn send(
        &self,
        req: &Request,
        exchange: &mut drain::Exchange,
        token: &Bytes,
        budget: &Budget,
        dest: Option<&Bytes>,
        mint: Option<(&Bytes, &mut Bytes)>,
    ) -> Result<i32, Error> {
        let body = self.expand(&req.body, token)?;
        let url = self.expand(&req.url, token)?;
        exchange.send(&url, &req.method, &body, budget, dest, mint)
    }
    fn request(&self, handler: &Handler, token: &Bytes, budget: &mut Budget) -> Result<i32, Error> {
        let req = &handler.request;
        drain::with_exchange(req.headers.len(), |exchange| {
            self.headers(exchange, req, token)?;
            if handler.dest.is_empty() {
                budget.begin()?;
                return self.send(req, exchange, token, budget, None, None);
            }
            let dest = self.expand(&handler.dest, token)?;
            if !allowed(&dest, false)? {
                return Ok(200);
            }
            budget.begin()?;
            let tmp = Bytes::join(&[&dest, b".part"])?;
            let status = self.send(req, exchange, token, budget, Some(&tmp), None)?;
            if !(200..300).contains(&status) {
                drain::remove(&tmp);
                return Ok(status);
            }
            let bak = Bytes::join(&[&dest, b".bak"])?;
            drain::remove(&bak);
            let had = drain::exists(&dest);
            if had && !drain::rename(&dest, &bak) {
                drain::remove(&tmp);
                return Err(Error::Sink);
            }
            if !drain::rename(&tmp, &dest) {
                drain::remove(&tmp);
                if had && !drain::rename(&bak, &dest) {
                    drain::restore_error(&dest)
                }
                return Err(Error::Sink);
            }
            drain::remove(&bak);
            drain::commit(&dest, builder::book(&dest));
            Ok(status)
        })
    }
}
