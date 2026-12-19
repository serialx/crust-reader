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
        unsafe { self.transfer(request, Some(body), None, &mut |_| true) }.map(|(_, r, b)| (r, b))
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
        unsafe { self.transfer(request, None, Some(dest), &mut |_| true) }.map(|(code, _, _)| code)
    }

    #[inline(never)]
    unsafe fn transfer(
        &mut self,
        get: Get,
        body: Option<&[u8]>,
        destination: Option<&[u8]>,
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(u32, Response, Vec<u8>), Error> {
        let slots = text::slots::<9>();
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
            sink: if destination.is_some() {
                None
            } else {
                Some(chunk)
            },
            progress: None,
        };
        let dest = pool.copy(span(destination.unwrap_or_default()));
        let user = pool.copy(span(get.auth.username));
        let pass = pool.copy(span(get.auth.password));
        let accept = pool.copy(span(get.accept));
        let language = pool.copy(span(get.language));
        let mut form = pool.empty();
        let mut status = 0;
        // Only bytes are read for these fields. configure constructs a
        // separate native Bearer string and catalog_entry owns current.
        let bytes = |s: &[u8]| NativeText {
            bytes: span(s),
            ..NativeText::EMPTY
        };
        let url = pool.copy(span(get.url));
        let request = Request {
            kind: if destination.is_some() {
                Kind::Download
            } else if body.is_some() {
                Kind::Form
            } else {
                Kind::Catalog
            },
            url: url.native(),
            username: user.native(),
            password: pass.native(),
            bearer: bytes(get.auth.bearer),
            accept: accept.native(),
            accept_language: language.native(),
            body: bytes(body.unwrap_or_default()),
            content_type: NativeText::EMPTY,
            destination: if destination.is_some() {
                dest.native()
            } else {
                NativeText::EMPTY
            },
            form_response: &mut form.value,
            consumer: &consumer,
            cancel_flag: ptr::null(),
            status_output: &mut status,
            last_status: &mut self.last_status,
            last_redirected: &mut self.last_redirected,
            capture_error_body: get.capture_error,
            downgrade_redirects: false,
            client_storage: self.storage.raw(),
            file_storage: if destination.is_some() {
                self.storage.file()
            } else {
                ptr::null_mut()
            },
        };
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
            copy(form.slice())?,
        ))
    }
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
            self.transfer(request, None, None, &mut sink)
                .map(|(_, r, _)| r)
        }
    }
    fn form(&mut self, url: &[u8], body: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        let request = Get {
            url,
            auth: Auth::default(),
            accept: b"",
            language: b"",
            capture_error: false,
        };
        let (_, r, bytes) = unsafe { self.transfer(request, Some(body), None, &mut |_| true) }?;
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
