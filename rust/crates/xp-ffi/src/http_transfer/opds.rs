//! Typed OPDS requests on the existing HTTP owner.
//! The owner of the client storage lends it exclusively for this visit.
#[path = "opds/physical.rs"]
mod physical;
use super::{
    abi::*,
    text::{self, Pool, Text},
    transfer, url,
};
use crate::opds::{
    auth::{Header, Login, Next, MAX_PAGE},
    client::*,
    Blocks, Error,
};
use core::{ffi::c_void, ptr};
extern crate alloc;
use alloc::vec::Vec;

pub struct Http {
    // The browser reads the last catalog answer after a failed login.
    // Direct form posts and implicit hops leave these values alone.
    pub last_status: i32,
    pub last_redirected: bool,
    leaves: &'static Leaves,
    storage: physical::Storage,
    blocks: fn() -> Blocks,
    notify: fn(Phase),
}

fn span(s: &[u8]) -> Bytes {
    Bytes::from_slice(s)
}

enum Operation<'a> {
    Catalog,
    Form(&'a [u8]),
    Download(&'a [u8]),
}

// A header pair lives through the following add_header call. The sink
// borrow ends before the synchronous transfer returns.
struct Context<'a, 'p> {
    sink: &'a mut dyn FnMut(&[u8]) -> bool,
    headers: &'a [Header<'a>],
    stopped: bool,
    name: Text<'p>,
    value: Text<'p>,
}
unsafe extern "C" fn header_at(
    p: *mut c_void,
    index: usize,
    name: *mut NativeText,
    value: *mut NativeText,
) {
    let c = &mut *p.cast::<Context>();
    let (k, v) = c.headers[index];
    c.name.assign(span(k));
    c.value.assign(span(v));
    *name = c.name.native();
    *value = c.value.native();
}
unsafe extern "C" fn chunk(p: *mut c_void, bytes: Bytes) -> bool {
    let c = &mut *p.cast::<Context>();
    c.stopped = !(c.sink)(bytes.slice());
    !c.stopped
}
impl Http {
    pub fn new(blocks: fn() -> Blocks, notify: fn(Phase)) -> Result<Self, Error> {
        let (storage, leaves) = physical::Storage::new()?;
        Ok(Self {
            last_status: 0,
            last_redirected: false,
            leaves,
            storage,
            blocks,
            notify,
        })
    }

    /// HttpDownloader::postForm: a direct form POST that also reports the
    /// answer status and keeps the body of any answer.
    pub fn post(&mut self, url: &[u8], body: &[u8]) -> Result<(Response, Vec<u8>), Error> {
        let request = Get {
            url,
            auth: Auth::default(),
            accept: b"",
            language: b"",
            capture_error: false,
        };
        unsafe { self.transfer(request, Operation::Form(body), &mut |_| true) }
            .map(|(_, r, b)| (r, b))
    }
    /// HttpDownloader::downloadToFile without progress, cancel or
    /// Content-Disposition. Returns its DownloadError number.
    pub fn download(&mut self, url: &[u8], auth: Auth, dest: &[u8]) -> Result<u32, Error> {
        let request = Get {
            url,
            auth,
            accept: b"",
            language: b"",
            capture_error: false,
        };
        unsafe { self.transfer(request, Operation::Download(dest), &mut |_| true) }
            .map(|(code, _, _)| code)
    }

    #[inline(never)]
    unsafe fn transfer(
        &mut self,
        get: Get,
        operation: Operation<'_>,
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(u32, Response, Vec<u8>), Error> {
        // Two custom header strings, two credentials and two operation
        // strings. The SDK copies each header before the next callback.
        let slots = text::slots::<6>();
        let pool = Pool::new(&*self.leaves.text, &slots);
        let mut context = Context {
            sink,
            headers: get.auth.headers,
            stopped: false,
            name: pool.empty(),
            value: pool.empty(),
        };
        let consumer = Consumer {
            context: ptr::addr_of_mut!(context).cast(),
            header_count: context.headers.len(),
            header_at,
            sink: if matches!(operation, Operation::Download(_)) {
                None
            } else {
                Some(chunk)
            },
            progress: None,
        };
        let user = pool.copy(span(get.auth.username));
        let pass = pool.copy(span(get.auth.password));
        let mut status = 0;
        let bytes = |s: &[u8]| NativeText {
            bytes: span(s),
            ..NativeText::EMPTY
        };
        let mut request = Request {
            kind: match operation {
                Operation::Catalog => Kind::Catalog,
                Operation::Form(_) => Kind::Form,
                Operation::Download(_) => Kind::Download,
            },
            url: bytes(get.url),
            username: user.native(),
            password: pass.native(),
            bearer: bytes(get.auth.bearer),
            accept: NativeText::EMPTY,
            accept_language: NativeText::EMPTY,
            body: NativeText::EMPTY,
            content_type: NativeText::EMPTY,
            destination: NativeText::EMPTY,
            form_response: ptr::null_mut(),
            consumer: &consumer,
            cancel_flag: ptr::null(),
            status_output: &mut status,
            last_status: &mut self.last_status,
            last_redirected: &mut self.last_redirected,
            capture_error_body: get.capture_error,
            downgrade_redirects: false,
            client_storage: self.storage.raw(),
            file_storage: ptr::null_mut(),
        };
        // Catalog owns the redirect URL inside catalog_entry. Other
        // operations also need a terminated URL for native logging.
        let (accept, language, url, destination);
        let mut form = None;
        match operation {
            Operation::Catalog => {
                accept = pool.copy(span(get.accept));
                language = pool.copy(span(get.language));
                request.accept = accept.native();
                request.accept_language = language.native();
            }
            Operation::Form(body) => {
                url = pool.copy(span(get.url));
                request.url = url.native();
                request.body = bytes(body);
                request.form_response = &mut form.insert(pool.empty()).value;
            }
            Operation::Download(path) => {
                destination = pool.copy(span(path));
                url = pool.copy(span(get.url));
                request.url = url.native();
                request.destination = destination.native();
                request.file_storage = self.storage.file();
            }
        }
        if get.capture_error {
            self.storage.arm();
        }
        let code = transfer::xp_http_transfer_retire_n5_n6_c2_c4_b2(&request, self.leaves);
        let ok = code == 0;
        let challenge = if get.capture_error {
            let answer = self.storage.answer();
            if context.stopped {
                Vec::new()
            } else {
                copy(answer)?
            }
        } else {
            Vec::new()
        };
        Ok((
            code,
            Response {
                ok,
                status,
                redirected: self.last_redirected,
                challenge,
            },
            form.as_ref()
                .map_or_else(|| Ok(Vec::new()), |text| copy(text.slice()))?,
        ))
    }
}

/// HttpDownloader::DownloadError numbers the browser compares.
pub const DOWNLOAD_ABORTED: u32 = 3;
pub const DOWNLOAD_UNAUTHORIZED: u32 = 4;

/// The download credentials of the native browser for a book or cover:
/// the download auth headers plus a separate "Authorization: Bearer"
/// header; the bearer field itself stays empty.
pub fn download_headers<'a>(
    auth: &Auth<'a>,
    bearer: &'a mut Vec<u8>,
) -> Result<Vec<Header<'a>>, Error> {
    let mut headers = Vec::new();
    headers.try_reserve_exact(auth.headers.len() + 1)?;
    headers.extend_from_slice(auth.headers);
    if !auth.bearer.is_empty() {
        bearer.try_reserve_exact(7 + auth.bearer.len())?;
        bearer.extend_from_slice(b"Bearer ");
        bearer.extend_from_slice(auth.bearer);
        headers.push((b"Authorization", &bearer[..]));
    }
    Ok(headers)
}

/// The file transfer the browser runs for a book (CatalogActivity::
/// downloadFile on the device) and the state it reads afterwards.
pub trait Downloads {
    /// Returns the HttpDownloader::DownloadError number.
    fn download(&mut self, url: &[u8], user: &[u8], password: &[u8], headers: &[Header]) -> u32;
    fn last_status(&self) -> i32;
    fn last_redirected(&self) -> bool;
    fn cancelled(&self) -> bool;
}

/// downloadBook's two attempts. A second one follows only a direct 401
/// from the catalog's own origin, after `authenticate` ran
/// authenticate_download (the caller keeps its status line and saves
/// changed tokens around it).
pub fn download_book<'s, D: Downloads>(
    client: &mut Client<'s, Http>,
    url: &[u8],
    origin: &[u8],
    downloads: &mut D,
    mut authenticate: impl FnMut(&mut Client<'s, Http>, &mut D) -> bool,
) -> Result<u32, Error> {
    let mut attempt = 0;
    loop {
        let result = {
            let auth = client.download_auth(url);
            let mut bearer = Vec::new();
            let headers = download_headers(&auth, &mut bearer)?;
            downloads.download(url, auth.username, auth.password, &headers)
        };
        if attempt != 0
            || result != DOWNLOAD_UNAUTHORIZED
            || downloads.last_status() != 401
            || downloads.last_redirected()
            || !client.http.same_origin(url, origin)
            || downloads.cancelled()
        {
            return Ok(result);
        }
        attempt += 1;
        let authenticated = authenticate(client, downloads);
        if downloads.cancelled() {
            return Ok(DOWNLOAD_ABORTED);
        }
        if !authenticated {
            return Ok(result);
        }
    }
}

/// loadDetailCover's transfer: HttpDownloader::downloadToFile with the
/// download credentials. Returns the DownloadError number.
pub fn download_cover(
    client: &mut Client<'_, Http>,
    url: &[u8],
    path: &[u8],
) -> Result<u32, Error> {
    // The auth borrows the server strings and tokens, which a transfer
    // leaves alone; only the HTTP owner is used mutably.
    let http: *mut Http = &mut client.http;
    let auth = client.download_auth(url);
    let mut bearer = Vec::new();
    let headers = download_headers(&auth, &mut bearer)?;
    let request = Auth {
        username: auth.username,
        password: auth.password,
        bearer: b"",
        headers: &headers,
    };
    unsafe { (*http).download(url, request, path) }
}

/// The LCP license GET: the catalog's download credentials with the bearer
/// sent by the transfer itself, at most `limit` bytes kept.
pub fn fetch_license(
    client: &mut Client<'_, Http>,
    url: &[u8],
    limit: usize,
    text: &mut Vec<u8>,
) -> Result<Response, Error> {
    let http: *mut Http = &mut client.http;
    let auth = client.download_auth(url);
    let request = Get {
        url,
        auth,
        accept: b"",
        language: b"",
        capture_error: false,
    };
    let mut oom = false;
    let sink = |bytes: &[u8]| {
        if text.len() + bytes.len() > limit {
            return false;
        }
        if text.try_reserve(bytes.len()).is_err() {
            oom = true;
            return false;
        }
        text.extend_from_slice(bytes);
        true
    };
    let response = unsafe { (*http).get(request, sink) }?;
    if oom {
        return Err(Error::Allocation);
    }
    Ok(response)
}

impl Transport for Http {
    fn phase(&mut self, phase: Phase) {
        (self.notify)(phase)
    }
    fn blocks(&self) -> fn() -> Blocks {
        self.blocks
    }
    fn same_origin(&self, a: &[u8], b: &[u8]) -> bool {
        // Both normalized strings stay in this local pool until compared.
        unsafe {
            let slots = text::slots::<2>();
            let pool = Pool::new(&*self.leaves.text, &slots);
            let first = url::origin(&pool, span(a));
            let second = url::origin(&pool, span(b));
            first.slice() == second.slice()
        }
    }
    fn resolve(&self, base: &[u8], path: &[u8]) -> Result<Vec<u8>, Error> {
        // xp_url_build initializes one native output. Release on either
        // result, including a failed copy into the retained Rust buffer.
        unsafe {
            let mut slot = core::mem::MaybeUninit::<TextStorage>::uninit();
            let mut out = MutableText {
                native_string: slot.as_mut_ptr().cast(),
                data: ptr::null_mut(),
                length: 0,
                capacity: 0,
            };
            let bytes = |s: &[u8]| NativeText {
                bytes: span(s),
                ..NativeText::EMPTY
            };
            url::xp_url_build_retire_c2(bytes(base), bytes(path), &mut out, self.leaves.text);
            let result = copy(out.view().bytes.slice());
            ((*self.leaves.text).release)(&mut out);
            result
        }
    }
    fn get(
        &mut self,
        request: Get,
        mut sink: impl FnMut(&[u8]) -> bool,
    ) -> Result<Response, Error> {
        unsafe {
            self.transfer(request, Operation::Catalog, &mut sink)
                .map(|(_, r, _)| r)
        }
    }
    fn form(&mut self, url: &[u8], body: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        let (r, bytes) = self.post(url, body)?;
        Ok(r.ok.then_some(bytes))
    }
    #[inline(never)]
    fn hop<'a>(&mut self, request: Login<'a>, timeout_ms: u32) -> Result<Next<'a>, Error> {
        // No guard or redirect loop here. Each SDK implicit step constructs
        // and destroys one SecureHttpClient, even when begin fails.
        unsafe {
            let sdk = &*self.leaves.sdk;
            let slots = text::slots::<3>();
            let pool = Pool::new(&*self.leaves.text, &slots);
            let url = pool.copy(span(request.url()));
            let mut response = physical::Response::acquire(&mut self.storage, sdk, url.native())?;
            Self::single(&mut response, request, timeout_ms, &pool)
        }
    }
}

unsafe extern "C" fn receive(p: *mut c_void, bytes: Bytes, _: *const Facts) -> bool {
    (*p.cast::<Capture>()).append(bytes.slice(), MAX_PAGE)
}
impl Http {
    // Called exclusively between acquire and release. All borrowed headers
    // expire at release and Login::respond retains only owned fields.
    unsafe fn single<'a>(
        response: &mut physical::Response,
        request: Login<'a>,
        timeout_ms: u32,
        pool: &Pool,
    ) -> Result<Next<'a>, Error> {
        let sdk = response.sdk;
        let storage = response.storage.raw();
        let mut headers = request.headers();
        // configure appends the build version to this prefix.
        let (_, agent) = headers.next().unwrap();
        let prefix = b"CrossPoint-ESP32-";
        debug_assert!(agent.starts_with(prefix));
        (sdk.configure)(
            storage,
            &Configuration {
                timeout_ms,
                insecure: true,
                basic_auth: false,
                user_agent: span(prefix),
                username: NativeText::EMPTY,
                password: NativeText::EMPTY,
            },
        );
        for (name, value) in headers.by_ref() {
            let key = pool.copy(span(name));
            let value = pool.copy(span(value));
            (sdk.add_header)(storage, key.native(), value.native());
        }
        drop(headers);
        let mut page = Capture::default();
        let callbacks = Callbacks {
            context: ptr::addr_of_mut!(page).cast(),
            chunk: receive,
            should_abort: None,
        };
        let method = if request.method() == b"GET" {
            c"GET"
        } else {
            c"POST"
        };
        let status = (sdk.send)(
            storage,
            method.as_ptr(),
            span(request.body()),
            &callbacks,
            &mut Facts::default(),
        );
        let page = page.finish()?;
        let fields = response.headers()?;
        request.respond(status, &fields, &page)
    }
}
