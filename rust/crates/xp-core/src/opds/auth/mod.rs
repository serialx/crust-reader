#![forbid(unsafe_code)]
//! Pure OPDS authentication helpers. The caller owns the 401 handshake,
//! response buffers and transport. Never log a request or callback URL.
use super::{Error, Vec};

mod cookies;
mod document;
mod form;
mod url;

pub use document::{document, string_field, Document};
pub use form::{login_form, percent_encode, Form};

pub const MAX_PAGE: usize = 16 * 1024;
pub const TIMEOUT_MS: u32 = 30000;
const STEPS: usize = 10;
// Local allocation budget per growable request field and for all cookie
// text together. Report exhaustion, never send truncated credentials.
const LIMIT: usize = 128 * 1024;

fn extend(out: &mut Vec<u8>, bytes: &[u8]) -> Result<(), Error> {
    if bytes.len() > LIMIT.saturating_sub(out.len()) {
        return Err(Error::Allocation);
    }
    out.try_reserve(bytes.len())?;
    out.extend_from_slice(bytes);
    Ok(())
}

pub type Header<'a> = (&'a [u8], &'a [u8]);

pub enum Next<'a> {
    Request(Login<'a>),
    Token(Vec<u8>),
}

/// A pending implicit login request. Its only headers are the SDK user
/// agent, cookies and form content type. Never attach catalog HttpAuth.
/// An SSO page can direct the form to a different host or scheme.
pub struct Login<'a> {
    user: &'a [u8],
    pass: &'a [u8],
    agent: Vec<u8>,
    url: Vec<u8>,
    body: Option<Vec<u8>>,
    cookies: Vec<u8>,
    jar: cookies::Jar,
    submitted: bool,
    step: usize,
}

impl<'a> Login<'a> {
    /// Call only on builds with the wolfSSL HTTP client, after the catalog
    /// client has admitted the challenge and resolved the authenticate link.
    pub fn start(
        start: &[u8],
        user: &'a [u8],
        pass: &'a [u8],
        version: &[u8],
    ) -> Result<Self, Error> {
        let url = url::authorize(start)?;
        url::parse(&url).ok_or(Error::Invalid)?;
        let mut agent = Vec::new();
        extend(&mut agent, b"CrossPoint-ESP32-")?;
        extend(&mut agent, version)?;
        Ok(Self {
            user,
            pass,
            agent,
            url,
            body: None,
            cookies: Vec::new(),
            jar: cookies::Jar::default(),
            submitted: false,
            step: 1,
        })
    }

    pub fn url(&self) -> &[u8] {
        &self.url
    }
    pub fn method(&self) -> &'static [u8] {
        if self.body.is_some() {
            b"POST"
        } else {
            b"GET"
        }
    }
    pub fn body(&self) -> &[u8] {
        self.body.as_deref().unwrap_or_default()
    }

    pub fn headers(&self) -> impl Iterator<Item = Header<'_>> {
        let headers: [Option<Header>; 3] = [
            Some((b"User-Agent", &self.agent)),
            (!self.cookies.is_empty()).then_some((b"Cookie", &self.cookies)),
            self.body
                .is_some()
                .then_some((b"Content-Type", b"application/x-www-form-urlencoded")),
        ];
        headers.into_iter().flatten()
    }

    /// Supply one response without automatic redirect following. Headers
    /// are in received order, names lowercased as in SecureHttpClient.
    /// Invalid maps to the SDK's false result. Allocation failure also
    /// consumes the attempt, so no partial request can escape.
    pub fn respond(
        mut self,
        status: i32,
        headers: &[Header],
        page: &[u8],
    ) -> Result<Next<'a>, Error> {
        if status < 0 {
            return Err(Error::Invalid);
        }
        self.cookies = Vec::new();
        self.body = None;
        // SecureHttpClient caps a response at 64 headers and 8192 wire bytes.
        if headers.len() > 64 || headers.iter().any(|(_, v)| v.len() > 8192) {
            return Err(Error::Invalid);
        }
        let host = url::cookie_host(&self.url);
        for &(name, value) in headers {
            if name == b"set-cookie" {
                self.jar.store(host, value)?;
            }
        }
        match status {
            300..400 => {
                let (_, location) = headers
                    .iter()
                    .find(|(k, _)| *k == b"location")
                    .ok_or(Error::Invalid)?;
                if location.is_empty() {
                    return Err(Error::Invalid);
                }
                if location.starts_with(b"opds://") {
                    return Ok(Next::Token(url::token(location)?));
                }
                self.url = url::resolve(&self.url, location)?;
            }
            200 => {
                let form = login_form(&page[..page.len().min(MAX_PAGE)], self.user, self.pass)?;
                if !form.found || (form.has_password && self.submitted) {
                    return Err(Error::Invalid);
                }
                if !form.action.is_empty() {
                    self.url = url::resolve(&self.url, &form.action)?;
                }
                self.submitted |= form.has_password;
                self.body = Some(form.body);
            }
            _ => return Err(Error::Invalid),
        }
        if self.step == STEPS {
            return Err(Error::Invalid);
        }
        self.step += 1;
        url::parse(&self.url).ok_or(Error::Invalid)?;
        self.cookies = self.jar.header(url::cookie_host(&self.url))?;
        Ok(Next::Request(self))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completed_fields_survive_bad_json() {
        let (ok, doc) = document(br#"{"authentication":[{"links":[{"rel":["refresh","authenticate"],"href":"/sign"}],"type":"auth/oauth/implicit"}],"bad":truX}"#).unwrap();
        assert!(!ok && doc.implicit);
        assert_eq!(doc.implicit_url, b"/sign");
        let (ok, value) = string_field(br#"{"k":"\uD83D\uDC40","k":"ignored"}"#, b"k").unwrap();
        assert!(ok && value == "👀".as_bytes());
    }

    #[test]
    fn form_priority_and_encoding() {
        let form = login_form(br#"<form><input name=user></form><form action="a&amp;b"><input name=t type=hidden value="&#39;"><input name=p type=password></form>"#, b"r", b"a&b").unwrap();
        assert!(form.has_password && form.action == b"a&b" && form.body == b"t=%27&p=a%26b");
    }

    #[test]
    fn federated_form_uses_cookies_but_no_catalog_headers() {
        let login = Login::start(b"https://a.test/start", b"r", b"fixture", b"test").unwrap();
        let Next::Request(post) = login
            .respond(
                200,
                &[(b"set-cookie", b"x=y; Domain=.test")],
                br#"<form action="//b.test/post"><input type=password name=p>"#,
            )
            .unwrap()
        else {
            panic!()
        };
        assert!(
            post.method() == b"POST"
                && post.url() == b"https://b.test/post"
                && post.body() == b"p=fixture"
        );
        assert!(post
            .headers()
            .map(|h| h.0)
            .eq([&b"User-Agent"[..], b"Cookie", b"Content-Type"]));
        let Next::Token(t) = post
            .respond(302, &[(b"location", b"opds://x#access_token=x%2By")], b"")
            .unwrap()
        else {
            panic!()
        };
        assert!(t == b"x+y");
    }

    #[test]
    fn no_partial_post_on_budget_exhaustion() {
        let pass = super::super::alloc::vec![b'a'; LIMIT];
        let html = b"<form><input name=p type=password>";
        let login = Login::start(b"https://a.test/", b"r", &pass, b"test").unwrap();
        assert!(matches!(
            login.respond(200, &[], html),
            Err(Error::Allocation)
        ));
        assert_eq!(
            login_form(html, b"r", &pass[2..]).unwrap().body.len(),
            LIMIT
        );
        assert_eq!(TIMEOUT_MS, 30000);
    }
}
