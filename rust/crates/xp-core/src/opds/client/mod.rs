#![deny(unsafe_code)]
//! OPDS protocol owner. Transport borrows a request only until its response
//! has been consumed. The implicit request is deliberately a separate path.
use super::{
    auth::{self, Header, Login, Next},
    json, search, Blocks, Error, Feed, Vec,
};

mod feed;

#[derive(Default, PartialEq)]
pub struct Tokens {
    pub access: Vec<u8>,
    pub refresh: Vec<u8>,
    pub endpoint: Vec<u8>,
}

pub struct Server<'a> {
    pub url: &'a [u8],
    pub username: &'a [u8],
    pub password: &'a [u8],
    pub headers: &'a [Header<'a>],
    pub language: &'a [u8],
    /// None on builds without wolfSSL.
    pub implicit_version: Option<&'a [u8]>,
}

#[derive(Default)]
pub struct Auth<'a> {
    pub username: &'a [u8],
    pub password: &'a [u8],
    pub bearer: &'a [u8],
    pub headers: &'a [Header<'a>],
}

#[derive(Clone, Copy)]
enum Resource {
    Feed,
    Probe,
    Publication,
    Other,
}

pub struct Get<'a> {
    pub url: &'a [u8],
    pub auth: Auth<'a>,
    pub accept: &'static [u8],
    pub language: &'a [u8],
    pub capture_error: bool,
}

pub struct Response {
    pub ok: bool,
    pub status: i32,
    pub redirected: bool,
    pub challenge: Vec<u8>,
}

#[derive(Clone, Copy)]
pub enum Phase {
    SigningIn,
    Retrying,
}

/// Use http_transfer::url for both operations. The SDK's implicit URLs
/// instead follow SecureHttpClient's resolver, implemented by auth::Login.
pub trait Transport {
    fn resolve(&self, base: &[u8], path: &[u8]) -> Result<Vec<u8>, Error>;
    fn same_origin(&self, a: &[u8], b: &[u8]) -> bool;
    fn blocks(&self) -> fn() -> Blocks;
    fn phase(&mut self, phase: Phase);
    /// Feed only 2xx chunks, plus 401 chunks for a probe. A false return
    /// cancels transfer and makes ok false even for status 200.
    fn get(&mut self, request: Get, sink: impl FnMut(&[u8]) -> bool) -> Result<Response, Error>;
    /// Direct form POST. Only return a body for 2xx (first 4096 bytes).
    fn form(&mut self, url: &[u8], body: &[u8]) -> Result<Option<Vec<u8>>, Error>;
    /// Exactly one send. Supply lower-case names in receive order while
    /// the response storage is live. No catalog headers, no auto-follow.
    fn hop<'a>(&mut self, request: Login<'a>, timeout_ms: u32) -> Result<Next<'a>, Error>;
}

#[derive(Debug, PartialEq)]
pub enum Failure {
    AuthFailed,
    CredentialsMissing,
    ParseFailed,
    FetchFailed,
    Allocation,
}

pub struct Client<'a, T> {
    pub http: T,
    pub server: Server<'a>,
    pub tokens: Tokens,
    basic: bool,
    missing: bool,
    dirty: bool,
}

impl<'a, T: Transport> Client<'a, T> {
    pub fn new(http: T, server: Server<'a>, tokens: Tokens) -> Self {
        Self {
            http,
            server,
            tokens,
            basic: false,
            missing: false,
            dirty: false,
        }
    }
    pub fn reset_auth(&mut self) {
        self.basic = false;
        self.missing = false;
    }
    pub fn basic(&self) -> bool {
        self.basic
    }
    pub fn missing(&self) -> bool {
        self.missing
    }
    pub fn dirty(&self) -> bool {
        self.dirty
    }
    pub fn download_auth(&self, url: &[u8]) -> Auth<'_> {
        self.server.auth(
            self.http.same_origin(self.server.url, url),
            self.basic,
            &self.tokens.access,
        )
    }
    fn get(
        &mut self,
        url: &[u8],
        kind: Resource,
        sink: impl FnMut(&[u8]) -> bool,
    ) -> Result<Response, Error> {
        let probe = matches!(kind, Resource::Probe);
        let auth = self.server.auth(
            self.http.same_origin(self.server.url, url),
            !probe && self.basic,
            if probe { b"" } else { &self.tokens.access },
        );
        let accept: &[u8] = match kind {
            Resource::Feed => b"application/opds+json,application/atom+xml;q=0.9,*/*;q=0.8",
            Resource::Publication => b"application/opds-publication+json,application/opds+json",
            Resource::Other | Resource::Probe => b"",
        };
        self.http.get(
            Get {
                url,
                auth,
                accept,
                language: if accept.is_empty() {
                    b""
                } else {
                    self.server.language
                },
                capture_error: probe,
            },
            sink,
        )
    }

    fn capture(&mut self, url: &[u8], kind: Resource) -> Result<(Response, Vec<u8>), Error> {
        let limit = if matches!(kind, Resource::Probe) {
            8192
        } else {
            16384
        };
        let mut capture = Capture::default();
        let response = self.get(url, kind, |bytes| capture.append(bytes, limit))?;
        Ok((response, capture.finish()?))
    }
    pub fn description(&mut self, url: &[u8]) -> Result<Vec<u8>, Error> {
        let mut parser = search::Description::default();
        let mut result = Ok(());
        let response = self.get(url, Resource::Other, |bytes| {
            result = parser.write(bytes);
            result.is_ok()
        })?;
        result?;
        parser.finish()?;
        if !response.ok || parser.template().is_empty() {
            return Err(Error::Invalid);
        }
        copy(parser.template())
    }
    pub fn publication(&mut self, url: &[u8]) -> Result<json::Publication, Error> {
        // The SDK parses even a partial transfer and tests validity alone.
        let (_, doc) = self.capture(url, Resource::Publication)?;
        parse_publication(self.server.primary(), &doc)
    }
    pub fn indirect(&mut self, url: &[u8]) -> Result<(Vec<u8>, bool), Error> {
        let (response, doc) = self.capture(url, Resource::Other)?;
        if !response.ok {
            return Err(Error::Invalid);
        }
        self.resolve_document(url, &doc)
    }
    #[inline(never)]
    fn resolve_document(&self, url: &[u8], doc: &[u8]) -> Result<(Vec<u8>, bool), Error> {
        let mut parser = json::Resolver::default();
        parser.write(doc)?;
        let epub = parser.finish()?;
        Ok((self.http.resolve(url, parser.href())?, epub))
    }

    // A rejected challenge commits cleared tokens. An allocation error,
    // even while installing a retried feed, must never schedule a write.
    fn attempt<R>(
        &mut self,
        run: impl FnOnce(&mut Self) -> Result<R, Failure>,
    ) -> Result<R, Failure> {
        self.dirty = false;
        let result = run(self);
        if matches!(result, Err(Failure::Allocation)) {
            self.dirty = false;
        }
        result
    }
    pub fn authenticate_download(&mut self, url: &[u8]) -> Result<bool, Failure> {
        self.attempt(|client| client.unauthorized(url, 0))
    }
    fn unauthorized(&mut self, url: &[u8], attempt: u8) -> Result<bool, Failure> {
        self.missing = false;
        if !self.http.same_origin(self.server.url, url) {
            return Ok(false);
        }
        self.dirty = true;
        self.http.phase(Phase::SigningIn);
        let refresh =
            attempt == 0 && !self.tokens.refresh.is_empty() && !self.tokens.endpoint.is_empty();
        if refresh {
            match self.refresh() {
                Ok(()) => return Ok(true),
                Err(Error::Allocation) => return Err(Failure::Allocation),
                Err(Error::Invalid) => {}
            }
        }
        if attempt >= 2 {
            return Ok(false);
        }
        match self.login(url) {
            Ok(grant) => {
                self.basic = matches!(grant, Grant::Basic);
                self.tokens = match grant {
                    Grant::Basic => Tokens::default(),
                    Grant::Bearer(tokens) => tokens,
                };
                Ok(true)
            }
            Err(Error::Invalid) => {
                self.basic = false;
                self.tokens.access.clear();
                if refresh {
                    self.tokens = Tokens::default();
                }
                Ok(false)
            }
            Err(Error::Allocation) => Err(Failure::Allocation),
        }
    }
    fn refresh(&mut self) -> Result<(), Error> {
        let mut form = copy(b"grant_type=refresh_token&refresh_token=")?;
        auth::percent_encode(&mut form, self.tokens.refresh.iter().copied())?;
        let response = self
            .http
            .form(&self.tokens.endpoint, &form)?
            .ok_or(Error::Invalid)?;
        let access = access(&response)?;
        let (ok, rotated) = auth::string_field(&response, b"refresh_token")?;
        self.tokens.access = access;
        if ok && !rotated.is_empty() {
            self.tokens.refresh = rotated;
        }
        Ok(())
    }
    fn login(&mut self, url: &[u8]) -> Result<Grant, Error> {
        let (res, body) = self.capture(url, Resource::Probe)?;
        if res.status != 401 || res.redirected {
            return Err(Error::Invalid);
        }
        // Completed fields survive a malformed suffix or truncated capture.
        let (_, doc) = auth::document(&body)?;
        drop(body);
        if self.server.username.is_empty() || self.server.password.is_empty() {
            self.missing = true;
            return Err(Error::Invalid);
        }
        if doc.password && !doc.token_url.is_empty() {
            let endpoint = self.http.resolve(url, &doc.token_url)?;
            let mut form = copy(b"grant_type=password&username=")?;
            auth::percent_encode(&mut form, self.server.username.iter().copied())?;
            form.try_reserve(10)?;
            form.extend_from_slice(b"&password=");
            auth::percent_encode(&mut form, self.server.password.iter().copied())?;
            let reply = self.http.form(&endpoint, &form)?.ok_or(Error::Invalid)?;
            let access = access(&reply)?;
            let (_, refresh) = auth::string_field(&reply, b"refresh_token")?;
            let endpoint = if refresh.is_empty() {
                Vec::new()
            } else if doc.refresh_url.is_empty() {
                endpoint
            } else {
                self.http.resolve(url, &doc.refresh_url)?
            };
            return Ok(Grant::Bearer(Tokens {
                access,
                refresh,
                endpoint,
            }));
        }
        if doc.implicit && !doc.implicit_url.is_empty() {
            let start = self.http.resolve(url, &doc.implicit_url)?;
            let version = self.server.implicit_version.ok_or(Error::Invalid)?;
            let mut request =
                Login::start(&start, self.server.username, self.server.password, version)?;
            loop {
                match self.http.hop(request, auth::TIMEOUT_MS)? {
                    Next::Request(next) => request = next,
                    Next::Token(access) => {
                        return Ok(Grant::Bearer(Tokens {
                            access,
                            ..Tokens::default()
                        }))
                    }
                }
            }
        }
        if doc.basic || offers_basic(&res.challenge) {
            return Ok(Grant::Basic);
        }
        Err(Error::Invalid)
    }
}

impl<'a> Server<'a> {
    fn primary(&self) -> &'a [u8] {
        self.language
            .split(|c| b",;-\0".contains(c))
            .next()
            .unwrap_or_default()
    }
    fn auth<'s>(&'s self, admitted: bool, basic: bool, bearer: &'s [u8]) -> Auth<'s> {
        if !admitted {
            return Auth::default();
        }
        Auth {
            username: if basic { self.username } else { b"" },
            password: if basic { self.password } else { b"" },
            bearer,
            headers: self.headers,
        }
    }
}

/// A bounded response sink. Geometric growth must not cross the cap
/// even when the socket returns oddly sized chunks.
#[derive(Default)]
pub struct Capture {
    bytes: Vec<u8>,
    failed: bool,
}
impl Capture {
    pub fn append(&mut self, chunk: &[u8], limit: usize) -> bool {
        let length = self.bytes.len();
        let take = chunk.len().min(limit.saturating_sub(length));
        if length + take > self.bytes.capacity() {
            let capacity = (length + take)
                .max(self.bytes.capacity().saturating_mul(2))
                .min(limit);
            if self.bytes.try_reserve_exact(capacity - length).is_err() {
                self.failed = true;
                return false;
            }
        }
        self.bytes.extend_from_slice(&chunk[..take]);
        true
    }
    pub fn finish(self) -> Result<Vec<u8>, Error> {
        if self.failed {
            Err(Error::Allocation)
        } else {
            Ok(self.bytes)
        }
    }
}

enum Grant {
    Basic,
    Bearer(Tokens),
}
pub fn copy(s: &[u8]) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    out.try_reserve_exact(s.len())?;
    out.extend_from_slice(s);
    Ok(out)
}
fn access(reply: &[u8]) -> Result<Vec<u8>, Error> {
    let (ok, value) = auth::string_field(reply, b"access_token")?;
    if !ok || value.is_empty() {
        return Err(Error::Invalid);
    }
    Ok(value)
}

fn offers_basic(mut s: &[u8]) -> bool {
    let space = |c: &u8| matches!(c, b' ' | b'\t');
    while !s.is_empty() {
        let start = s.iter().position(|c| !space(c)).unwrap_or(s.len());
        let part = &s[start..];
        if part
            .get(..5)
            .is_some_and(|name| name.eq_ignore_ascii_case(b"basic"))
        {
            let params = &part[5..];
            if params.is_empty()
                || (space(&params[0]) && params.iter().find(|c| !space(c)) != Some(&b'='))
            {
                return true;
            }
        }
        let mut quoted = false;
        while let Some((&c, rest)) = s.split_first() {
            s = rest;
            match c {
                b'"' => quoted = !quoted,
                b'\\' if quoted && !s.is_empty() => s = &s[1..],
                b',' if !quoted => break,
                _ => {}
            }
        }
    }
    false
}

// The parsers run after the capture returns, out of line, so their state is
// never on the stack under the HTTP read.
#[inline(never)]
fn parse_publication(primary: &[u8], doc: &[u8]) -> Result<json::Publication, Error> {
    let mut parser = json::PublicationParser::new(primary);
    parser.write(doc)?;
    parser.finish()?;
    Ok(parser.into_publication())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_scheme_is_not_a_quoted_value_or_parameter() {
        assert!(!offers_basic(
            br#"Digest realm="a\", Basic x", Basic = other"#
        ));
        assert!(!offers_basic(b"Bearer realm=x, Basic, other"));
        assert!(offers_basic(b"Bearer realm=x,\tbAsIc\trealm=x"));
        assert!(offers_basic(b"  Basic"));
    }

    #[test]
    fn odd_chunks_stay_inside_the_probe_and_publication_limits() {
        for limit in [8192, 16384] {
            let mut sink = Capture::default();
            for _ in 0..70 {
                assert!(sink.append(&[42; 257], limit));
                assert!(sink.bytes.capacity() <= limit);
            }
            assert_eq!(sink.finish().unwrap().len(), limit);
        }
    }
}
