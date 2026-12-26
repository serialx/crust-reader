#![forbid(unsafe_code)]
use super::*;

pub struct ContextVars<'a> {
    pub identity: Identity<'a>,
    pub nav: Navigation,
    pub credentials: Credentials,
    // An allocation failed in this step. The catalog screen then shows the
    // memory error, never the result the failed step fell back to.
    pub memory: core::cell::Cell<bool>,
}
impl ContextVars<'_> {
    /// `r`, noting an allocation failure.
    pub fn reserve<T, E>(&self, r: Result<T, E>) -> Option<T> {
        if r.is_err() {
            self.memory.set(true)
        }
        r.ok()
    }
    /// `join`, noting an allocation failure.
    pub fn join(&self, parts: &[&[u8]]) -> Option<Bytes> {
        self.reserve(join(parts).ok_or(()))
    }
}
pub type Item<'a> = [&'a [u8]; 4]; // id, title, author, URL
pub struct Variables<'a> {
    ctx: &'a ContextVars<'a>,
    item: Option<Item<'a>>,
    list_id: &'a [u8],
    limit: usize,
    offset: usize,
}

pub enum Paging {
    Static,
    Server,
    Sized,
}

fn pick<'a>(value: &'a [u8], fallback: &'a [u8]) -> &'a [u8] {
    if value.is_empty() {
        fallback
    } else {
        value
    }
}
impl Document {
    pub fn active(&self, n: &Navigation) -> (&[u8], &[u8], &[u8]) {
        let b = &self.browse;
        if !n.query.is_empty() {
            return (
                b"",
                pick(&self.search.url, &b.url),
                pick(&self.search.body, &b.body),
            );
        }
        if let Some((i, l)) = n.list.and_then(|i| Some((i, self.lists.get(i)?))) {
            let prefix = if i >= self.fixed && rooted(&l.url) {
                &self.list_origin[..]
            } else {
                b""
            };
            return (prefix, pick(&l.url, &b.url), pick(&l.body, &b.body));
        }
        (b"", &b.url, &b.body)
    }
    pub fn paging(&self, n: &Navigation) -> Paging {
        let (prefix, url, body) = self.active(n);
        let flags = self.browse.headers.iter().fold(
            page_template(prefix) | page_template(url) | page_template(body),
            |f, (_, s)| f | page_template(s),
        );
        if flags & 2 != 0 {
            Paging::Server
        } else if flags & 1 == 0 {
            Paging::Static
        } else if flags & 4 != 0 {
            Paging::Sized
        } else {
            Paging::Server
        }
    }
    pub fn variables<'a>(&'a self, ctx: &'a ContextVars, item: Option<Item<'a>>) -> Variables<'a> {
        let list_id = ctx
            .nav
            .list
            .and_then(|i| self.lists.get(i))
            .map_or(&[][..], |l| l.id.as_slice());
        Variables {
            ctx,
            item,
            list_id,
            limit: self.page_size + usize::from(!matches!(self.paging(&ctx.nav), Paging::Sized)),
            offset: (ctx.nav.page.max(1) as usize - 1) * self.page_size,
        }
    }
    pub fn expand(
        &self,
        ctx: &ContextVars,
        spec: &Spec,
        item: Option<Item>,
        poll: Option<&[u8]>,
    ) -> Option<Spec> {
        Some(
            self.variables(ctx, item)
                .build(spec, b"", (&spec.url, &spec.body), poll, false, None)?
                .spec,
        )
    }
    pub fn details_url(&self, ctx: &ContextVars, item: Item, url: &[u8]) -> Option<Bytes> {
        let path = self
            .variables(ctx, Some(item))
            .expand(b"", url, true, WIRE, None)?;
        if !rooted(&path) {
            return Some(path);
        }
        let (prefix, browse, _) = self.active(&ctx.nav);
        let mut base = Bytes::new();
        let mut authority = false;
        self.variables(ctx, None)
            .stream(prefix, browse, &[], |byte| {
                if b"/?#".contains(&byte) && authority {
                    return Some(false);
                }
                ctx.reserve(base.try_reserve(1))?;
                base.push(byte);
                authority |= base.ends_with(b"://");
                Some(true)
            })?;
        let prefix = origin(&base);
        (cost(prefix) + cost(&path) <= WIRE).then(|| ctx.join(&[prefix, &path]))?
    }
    pub fn file(
        &self,
        ctx: &ContextVars,
        item: Item,
        source: Option<(&[u8], &[u8])>,
    ) -> Option<(RequestBytes, bool)> {
        let (prefix, url, headers) = match source {
            None => (&[][..], self.download.url.as_slice(), true),
            Some((api, path)) if rooted(path) && !origin(api).is_empty() => {
                (origin(api), path, true)
            }
            Some((_, path)) => (&[][..], path, false),
        };
        let empty = Spec::default();
        let spec = if headers { &self.download } else { &empty };
        let mut file = self.variables(ctx, Some(item)).build(
            spec,
            prefix,
            (url, b""),
            None,
            source.is_some(),
            Some((&self.user, &self.pass)),
        )?;
        file.spec.method = ctx.join(&[b"GET"])?;
        Some((file, headers))
    }
}

pub fn cost(url: &[u8]) -> usize {
    url.iter()
        .map(|&c| if (33..127).contains(&c) { 1 } else { 3 })
        .sum()
}

struct Rule<'a> {
    key: Cow<'a, [u8]>,
    value: &'a [u8],
    encode: bool,
}
struct Output<'a> {
    stage: usize,
    bytes: &'a [u8],
    pos: usize,
    encode: bool,
}
impl Output<'_> {
    fn byte(&self) -> Option<(u8, usize)> {
        if !self.encode {
            return self.bytes.get(self.pos).map(|&v| (v, 1));
        }
        let b = *self.bytes.get(self.pos / 3)?;
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            return Some((b, 3));
        }
        let hex = b"0123456789ABCDEF";
        Some((
            [b'%', hex[(b >> 4) as usize], hex[(b & 15) as usize]][self.pos % 3],
            1,
        ))
    }
}

impl Variables<'_> {
    // Substitution is a pipeline. A replacement may combine with following
    // input to form a later key. Only one pending prefix per stage is needed.
    fn stream(
        &self,
        prefix: &[u8],
        input: &[u8],
        extra: &[(&[u8], &[u8])],
        mut emit: impl FnMut(u8) -> Option<bool>,
    ) -> Option<()> {
        if !prefix.contains(&b'{') && !input.contains(&b'{') {
            for &b in prefix.iter().chain(input) {
                if !emit(b)? {
                    break;
                }
            }
            return Some(());
        }
        let c = &self.ctx.credentials;
        let id = &self.ctx.identity;
        let n = &self.ctx.nav;
        let mut rules = Vec::new();
        if c.config.len() > 512
            || c.config
                .iter()
                .filter(|(k, v)| k.len() > 240 || v.len() > 240)
                .count()
                > 8
        {
            return None;
        }
        self.ctx
            .reserve(rules.try_reserve_exact(22 + c.config.len()))?;
        rules.push(Rule {
            key: Cow::Borrowed(b"{token}"),
            value: &c.token,
            encode: false,
        });
        for (k, v) in &c.config {
            rules.push(Rule {
                key: Cow::Owned(self.ctx.join(&[b"{cfg.", k, b"}"])?),
                value: v,
                encode: false,
            })
        }
        let mut digits = [[0u8; 32]; 4];
        let [api, page, limit, offset] = &mut digits;
        use xp_core::json::number::integer;
        let mut bind = |key: &'static [u8], value, encode| {
            rules.push(Rule {
                key: Cow::Borrowed(key),
                value,
                encode,
            })
        };
        bind(b"{firmware_family}", id.family, false);
        bind(b"{firmware_version}", id.version, false);
        bind(b"{plugin_capabilities}", id.capabilities, false);
        bind(b"{plugin_api}", integer(id.api as u64, api), false);
        bind(b"{page}", integer(n.page.max(1) as u64, page), false);
        bind(b"{limit}", integer(self.limit as u64, limit), false);
        bind(b"{offset}", integer(self.offset as u64, offset), false);
        bind(b"{list_id}", self.list_id, false);
        bind(b"{list_id_enc}", self.list_id, true);
        bind(b"{query}", &n.query, true);
        bind(b"{query_raw}", &n.query, false);
        if let Some([id, title, author, url]) = self.item {
            bind(b"{id}", id, false);
            bind(b"{title}", title, false);
            bind(b"{author}", author, false);
            bind(b"{url}", url, false);
            bind(b"{id_enc}", id, true);
            bind(b"{title_enc}", title, true);
            bind(b"{author_enc}", author, true);
            bind(b"{url_enc}", url, true);
        }
        for &(key, value) in extra {
            rules.push(Rule {
                key: Cow::Borrowed(key),
                value,
                encode: false,
            })
        }
        let mut stack = Vec::new();
        self.ctx.reserve(stack.try_reserve_exact(2 + rules.len()))?;
        for bytes in [input, prefix] {
            stack.push(Output {
                stage: 0,
                bytes,
                pos: 0,
                encode: false,
            })
        }
        // Keep the keys stable while a pending prefix borrows one.
        let mut matched = Vec::new();
        self.ctx.reserve(matched.try_reserve_exact(rules.len()))?;
        matched.resize(rules.len(), 0usize);
        loop {
            let (stage, next) = match stack.last() {
                Some(top) => match top.byte() {
                    None => {
                        stack.pop();
                        continue;
                    }
                    v => (top.stage, v),
                },
                None => (0, None),
            };
            let mut consumed = true;
            let mut handled = false;
            for i in stage..rules.len() {
                let r = &rules[i];
                let m = &mut matched[i];
                if next.map(|(b, _)| b) == Some(r.key[*m]) {
                    *m += 1;
                    if *m == r.key.len() {
                        *m = 0;
                        if let Some(top) = stack.last_mut() {
                            top.pos += next?.1
                        }
                        consumed = false;
                        if !r.value.is_empty() {
                            stack.push(Output {
                                stage: i + 1,
                                bytes: r.value,
                                pos: 0,
                                encode: r.encode,
                            })
                        }
                    }
                } else if *m != 0 {
                    let count = (1..=*m).find(|&k| r.key[k..*m] == r.key[..*m - k])?;
                    *m -= count;
                    stack.push(Output {
                        stage: i + 1,
                        bytes: &r.key[..count],
                        pos: 0,
                        encode: false,
                    });
                    consumed = false;
                } else {
                    continue;
                }
                handled = true;
                break;
            }
            if !handled {
                let Some((byte, _)) = next else {
                    return Some(());
                };
                if !emit(byte)? {
                    return Some(());
                }
            }
            if consumed {
                stack.last_mut()?.pos += next?.1
            }
        }
    }

    pub fn expand(
        &self,
        prefix: &[u8],
        input: &[u8],
        url: bool,
        mut left: usize,
        poll: Option<&[u8]>,
    ) -> Option<Bytes> {
        let mut out = Vec::new();
        let binding = [(&b"{device_code}"[..], poll.unwrap_or_default())];
        self.stream(
            prefix,
            input,
            if poll.is_some() { &binding } else { &[] },
            |b| {
                left = left.checked_sub(if url { cost(&[b]) } else { 1 })?;
                self.ctx.reserve(out.try_reserve(1))?;
                out.push(b);
                Some(true)
            },
        )?;
        Some(out)
    }

    pub fn build(
        &self,
        spec: &Spec,
        prefix: &[u8],
        (url, body): (&[u8], &[u8]),
        poll: Option<&[u8]>,
        literal: bool,
        auth: Option<(&[u8], &[u8])>,
    ) -> Option<RequestBytes> {
        let mut left = WIRE;
        let mut basic = None;
        if let Some((u, p)) = auth {
            let nonempty = |s| {
                let mut any = false;
                self.stream(b"", s, &[], |_| {
                    any = true;
                    Some(false)
                })?;
                Some(any)
            };
            if nonempty(u)? && nonempty(p)? {
                let overhead = b"AuthorizationBasic ".len();
                let raw = 3 * ((WIRE - overhead) / 4) - 1;
                let user = self.expand(b"", u, false, raw, None)?;
                let pass = self.expand(b"", p, false, raw - user.len(), None)?;
                left -= overhead + 4 * ((user.len() + pass.len() + 3) / 3);
                basic = Some((user, pass))
            }
        }
        let mut headers = Fields::new();
        self.ctx
            .reserve(headers.try_reserve_exact(spec.headers.len()))?;
        for (key, value) in &spec.headers {
            left = left.checked_sub(key.len())?;
            let value = self.expand(b"", value, false, left, None)?;
            left -= value.len();
            headers.push((self.ctx.join(&[key])?, value));
        }
        let url = if literal {
            if cost(prefix) + cost(url) > left {
                return None;
            }
            self.ctx.join(&[prefix, url])?
        } else {
            self.expand(prefix, url, true, left, poll)?
        };
        let body = self.expand(b"", body, false, left.checked_sub(cost(&url))?, poll)?;
        Some(RequestBytes {
            spec: Spec {
                url,
                method: self.ctx.join(&[&spec.method])?,
                body,
                headers,
            },
            basic,
        })
    }
}

impl Variables<'_> {
    pub fn sidecar(&self, input: &[u8], digest: &[u8], dest: &[u8]) -> Option<Bytes> {
        let mut out = Bytes::new();
        self.stream(b"", input, &[(b"{md5}", digest), (b"{dest}", dest)], |b| {
            if out.len() == WIRE {
                return None;
            }
            self.ctx.reserve(out.try_reserve(1))?;
            out.push(b);
            Some(true)
        })?;
        Some(out)
    }
}
