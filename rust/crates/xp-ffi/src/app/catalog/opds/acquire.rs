//! Book acquisition: plain downloads (downloadBook), LCP fulfilment and the
//! passphrase unlock (downloadLcpBook, requestLcpUnlock, startLcpUnlock,
//! promptLcpPassphrase) and the device enrolment of LcpDevice.cpp.
use super::*;
use crate::web_jobs::lcp::{self, Op};
use core::{ffi::c_void, mem::MaybeUninit};

const STAGING_DIR: &CStr = c"/.crosspoint/tmp";
const STAGING_FILE: &[u8] = b"/.crosspoint/tmp/opds-download.epub";
const MAX_LICENSE_BYTES: usize = 256 * 1024;
const LICENSE_TYPE: &[u8] = b"application/vnd.readium.lcp.license.v1.0+json";
/// StreamingJsonParser::MAX_NESTING.
const MAX_NESTING: usize = 32;

/// A fulfilled LCP book awaiting its passphrase.
pub(super) struct Pending {
    license: License,
    text: Vec<u8>,
    path: Text,
}

/// A native LcpLicense constructed in a Rust block, destroyed on drop.
struct License(Box<[usize; native::LICENSE_WORDS]>);
impl License {
    fn parse(json: &[u8]) -> Option<Result<Self, ()>> {
        let mut block = unsafe {
            crate::app::stable_owner::allocate(|p: *mut [usize; native::LICENSE_WORDS]| {
                p.write_bytes(0, 1)
            })
        }?;
        let ok = unsafe { (IO.license)(block.as_mut_ptr().cast(), json.as_ptr(), json.len()) };
        let license = Self(block);
        Some(if ok { Ok(license) } else { Err(()) })
    }
    fn field(&self, f: u32) -> &[u8] {
        unsafe { (IO.license_field)(self.0.as_ptr().cast(), f).slice() }
    }
    fn provider(&self) -> &[u8] {
        self.field(0)
    }
    fn hint(&self) -> &[u8] {
        self.field(1)
    }
}
impl Drop for License {
    fn drop(&mut self) {
        unsafe { (IO.license_drop)(self.0.as_mut_ptr().cast()) }
    }
}

enum Unlock {
    Ok,
    WrongPassphrase,
    Failed,
}

fn auth_headers<'a>(auth: &Auth<'a>, bearer: &'a mut Vec<u8>) -> Option<Vec<(&'a [u8], &'a [u8])>> {
    let mut headers = Vec::new();
    headers.try_reserve_exact(auth.headers.len() + 1).ok()?;
    headers.extend_from_slice(auth.headers);
    if !auth.bearer.is_empty() {
        bearer.try_reserve_exact(7 + auth.bearer.len()).ok()?;
        bearer.extend_from_slice(b"Bearer ");
        bearer.extend_from_slice(auth.bearer);
        headers.push((b"Authorization", &bearer[..]));
    }
    Some(headers)
}

impl Opds {
    /// downloadBook.
    pub(super) fn download_book(&mut self, shell: &Shell<Self>, book: details::Book) {
        if book.lcp {
            self.download_lcp(shell, book);
            return;
        }
        shell.begin_download(book.title.bytes());
        let Some(mut url) = self
            .feed_url()
            .and_then(|feed| self.resolve(&feed, book.href.bytes()))
        else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        if book.indirect {
            match self.client().indirect(&url) {
                Ok((resolved, _)) => url = resolved,
                Err(_) => {
                    shell.fail(STR_OPDS_NOT_A_BOOK, b"");
                    return;
                }
            }
        }
        let Some(mut filename) = self.destination(book.author.bytes(), book.title.bytes()) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let format = browse::FilenameFormat::from_setting(unsafe { *(SERVERS.format)() });
        let server_name = format == browse::FilenameFormat::ServerFilename
            && unsafe { (IO.ensure_directory)(STAGING_DIR.as_ptr()) };
        let Ok(path) = Text::copy(if server_name {
            STAGING_FILE
        } else {
            filename.bytes()
        }) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let Ok(url_text) = Text::copy(&url) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        log(Log::Downloading, c(&url_text), c(&path), 0);
        self.release(shell);

        let mut disposition = Text::default();
        let mut result;
        let mut attempt = 0;
        loop {
            {
                let client = self.client.as_ref().expect("client exists after enter");
                let auth = client.download_auth(&url);
                let mut bearer = Vec::new();
                let Some(headers) = auth_headers(&auth, &mut bearer) else {
                    shell.fail(STR_MEMORY_ERROR, b"");
                    return;
                };
                result = shell.download(Transfer {
                    url: &url,
                    dest: path.bytes(),
                    user: auth.username,
                    password: auth.password,
                    headers: &headers,
                    post: None,
                    disposition: server_name.then_some(&mut disposition),
                });
            }
            use crate::opds::client::Transport;
            let normalized: &[u8] = unsafe { &*ptr::from_ref(&self.account.normalized[..]) };
            let same = self.client().http.same_origin(&url, normalized);
            if attempt != 0
                || result != Download::Unauthorized
                || shell.last_status() != 401
                || shell.last_redirected()
                || !same
                || shell.cancel_requested()
            {
                break;
            }
            attempt += 1;
            let mut title = Text::default();
            shell.status(&mut title);
            let authenticated = matches!(self.client().authenticate_download(&url), Ok(true));
            shell.set_status(title.bytes());
            if self.client().dirty() {
                self.persist_tokens();
            }
            if shell.cancel_requested() {
                result = Download::Aborted;
                break;
            }
            if !authenticated {
                break;
            }
        }

        if result == Download::Ok && server_name {
            let mut name = Vec::new();
            match browse::server_filename(disposition.bytes(), &url, &mut name) {
                Ok(true) => {
                    let cut = filename
                        .bytes()
                        .iter()
                        .rposition(|&c| c == b'/')
                        .map_or(0, |i| i + 1);
                    let mut renamed = Text::default();
                    if renamed
                        .assign_parts(&[&filename.bytes()[..cut], &name])
                        .is_err()
                    {
                        shell.fail(STR_MEMORY_ERROR, b"");
                        return;
                    }
                    filename = renamed;
                }
                Ok(false) => {}
                Err(_) => {
                    shell.fail(STR_MEMORY_ERROR, b"");
                    return;
                }
            }
            unsafe {
                if !(IO.replace)(c(&path), c(&filename)) {
                    log(Log::MoveFailed, c(&filename), ptr::null(), 0);
                    (IO.remove)(c(&path));
                    result = Download::FileError;
                }
            }
        }
        if result == Download::Ok && !self.verify(shell, &filename) {
            return;
        }
        shell.finish_download(result, b"");
    }

    /// verifyAndRegisterEpub.
    fn verify(&self, shell: &Shell<Self>, filename: &Text) -> bool {
        let mut magic = [0u8; 4];
        unsafe { (IO.magic)(c(filename), magic.as_mut_ptr()) };
        if magic != *b"PK\x03\x04" {
            log(
                Log::NotEpub,
                ptr::null(),
                ptr::null(),
                i32::from_be_bytes(magic),
            );
            unsafe { (IO.remove)(c(filename)) };
            shell.fail(STR_OPDS_NOT_A_BOOK, b"");
            return false;
        }
        clear_book_cache(filename);
        mark_library_dirty();
        true
    }

    /// downloadLcpBook.
    fn download_lcp(&mut self, shell: &Shell<Self>, book: details::Book) {
        shell.begin_download(book.title.bytes());
        let Some(license_url) = self
            .feed_url()
            .and_then(|feed| self.resolve(&feed, book.href.bytes()))
        else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let mut text = Vec::new();
        let response = {
            let client = self.client.as_mut().expect("client exists after enter");
            // The auth fields borrow the server strings and tokens, which the
            // transfer leaves alone.
            let auth: Auth<'static> =
                unsafe { core::mem::transmute(client.download_auth(&license_url)) };
            let auth = Auth {
                username: unsafe { &*ptr::from_ref(auth.username) },
                password: unsafe { &*ptr::from_ref(auth.password) },
                bearer: unsafe { &*ptr::from_ref(auth.bearer) },
                headers: unsafe { &*ptr::from_ref(auth.headers) },
            };
            use crate::opds::client::{Get, Transport};
            client.http.get(
                Get {
                    url: &license_url,
                    auth,
                    accept: b"",
                    language: b"",
                    capture_error: false,
                },
                |bytes| {
                    if text.len() + bytes.len() > MAX_LICENSE_BYTES
                        || text.try_reserve(bytes.len()).is_err()
                    {
                        return false;
                    }
                    text.extend_from_slice(bytes);
                    true
                },
            )
        };
        let (ok, status) = match response {
            Ok(r) => (r.ok, r.status),
            Err(_) => (false, 0),
        };
        if !ok || text.is_empty() {
            log(Log::LicenseFailed, ptr::null(), ptr::null(), status);
            shell.fail(STR_FETCH_FEED_FAILED, b"");
            return;
        }
        let license = match License::parse(&text) {
            Some(Ok(license)) => license,
            Some(Err(())) => {
                shell.fail(STR_OPDS_NOT_A_BOOK, b"");
                return;
            }
            None => {
                shell.fail(STR_MEMORY_ERROR, b"");
                return;
            }
        };
        let (Some(filename), Ok(url_text)) = (
            self.destination(book.author.bytes(), book.title.bytes()),
            Text::copy(&license_url),
        ) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        log(Log::Fulfill, c(&url_text), c(&filename), 0);
        self.release(shell);
        let fulfill = native::bytes(unsafe { IO.fulfill_url });
        let result = shell.download(Transfer {
            url: fulfill,
            dest: filename.bytes(),
            user: b"",
            password: b"",
            headers: &[],
            post: Some((&text, LICENSE_TYPE)),
            disposition: None,
        });
        if result != Download::Ok {
            shell.finish_download(result, b"");
            return;
        }
        if !self.verify(shell, &filename) {
            return;
        }
        self.lcp = Some(Pending {
            license,
            text,
            path: filename,
        });
        self.start_unlock(shell);
    }

    /// startLcpUnlock.
    fn start_unlock(&mut self, shell: &Shell<Self>) {
        let saved = self
            .lcp
            .as_ref()
            .map(|p| p.license.provider())
            .filter(|p| !p.is_empty())
            .and_then(stores::passphrase);
        if let Some(saved) = saved.filter(|s| !s.is_empty()) {
            match self.request_unlock(shell, &saved) {
                Unlock::Ok => {
                    self.start(shell);
                    return;
                }
                Unlock::Failed => return,
                Unlock::WrongPassphrase => {}
            }
        }
        self.prompt(shell, false);
    }

    /// promptLcpPassphrase.
    fn prompt(&mut self, shell: &Shell<Self>, retry: bool) {
        shell.rows(|_, state| state.set_mode(AUTH));
        shell.set_status_id(STR_LCP_PASSPHRASE);
        shell.request(false);
        let hint = self
            .lcp
            .as_ref()
            .map(|p| p.license.hint())
            .unwrap_or_default();
        let title = if retry {
            tr_bytes(STR_LCP_WRONG_PASSPHRASE)
        } else if !hint.is_empty() {
            hint
        } else {
            tr_bytes(STR_LCP_PASSPHRASE)
        };
        let launched = shell.keyboard(&Keyboard {
            title,
            initial: b"",
            maximum: 0,
            password: false,
        });
        if !launched {
            shell.fail(STR_MEMORY_ERROR, b"");
        }
    }

    /// The passphrase keyboard returned.
    pub(super) fn passphrase_entered(&mut self, shell: &Shell<Self>, text: Option<&[u8]>) {
        let Some(pass) = text else {
            // Keep the book: without its key the reader shows the DRM message.
            self.start(shell);
            return;
        };
        let mut key = [0u8; 32];
        unsafe { (IO.user_key)(pass.as_ptr(), pass.len(), key.as_mut_ptr()) };
        let mut hex = [0u8; 64];
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        for (pair, b) in hex.chunks_exact_mut(2).zip(key) {
            pair[0] = DIGITS[usize::from(b >> 4)];
            pair[1] = DIGITS[usize::from(b & 15)];
        }
        match self.request_unlock(shell, &hex) {
            Unlock::Ok => {
                // Best effort: on failure the reader types it again next time.
                if let Some(p) = self.lcp.as_ref().map(|p| p.license.provider()) {
                    if !p.is_empty() {
                        stores::put_passphrase(p, &hex);
                    }
                }
                self.start(shell);
            }
            Unlock::WrongPassphrase => self.prompt(shell, true),
            Unlock::Failed => {}
        }
    }

    /// requestLcpUnlock.
    fn request_unlock(&mut self, shell: &Shell<Self>, user_key: &[u8]) -> Unlock {
        shell.set_status_id(STR_LOADING);
        shell.request(true);
        let Some(pending) = self.lcp.take() else {
            return Unlock::Failed;
        };
        let result = self.unlock(shell, &pending, user_key);
        self.lcp = Some(pending);
        result
    }
    fn unlock(&mut self, shell: &Shell<Self>, pending: &Pending, user_key: &[u8]) -> Unlock {
        let mut id = Vec::new();
        let mut not_enrollable = false;
        if !self.enroll(&mut id, &mut not_enrollable, false) {
            shell.fail(
                if not_enrollable {
                    STR_LCP_OFFICIAL_BUILD
                } else {
                    STR_DOWNLOAD_FAILED
                },
                b"",
            );
            return Unlock::Failed;
        }
        if !unsafe {
            crate::json_slice::xp_json_license_document(
                pending.text.as_ptr(),
                pending.text.len(),
                MAX_NESTING,
            )
        } {
            shell.fail(STR_DOWNLOAD_FAILED, b"");
            return Unlock::Failed;
        }
        let unlock_url = native::bytes(unsafe { IO.unlock_url });
        for attempt in 0..2 {
            let Some(request) = unlock_request(&id, user_key, &pending.text) else {
                break;
            };
            let (ok, status, response) = match self.client().http.post(unlock_url, &request) {
                Ok((r, body)) => (r.ok, r.status, body),
                Err(_) => (false, 0, Vec::new()),
            };
            if status == 401 && attempt == 0 {
                self.forget();
                if !self.enroll(&mut id, &mut not_enrollable, false) {
                    break;
                }
                continue;
            }
            if status == 403 {
                return Unlock::WrongPassphrase;
            }
            if status == 422 {
                shell.fail(STR_LCP_UNSUPPORTED, b"");
                return Unlock::Failed;
            }
            let mut content = [0u8; 32];
            let parsed = if ok {
                browse::parse_unlock(&response)
            } else {
                None
            };
            let Some((_, expires)) = parsed.filter(|(key, _)| self.unwrap(key, &mut content))
            else {
                log(Log::UnlockFailed, ptr::null(), ptr::null(), status);
                break;
            };
            if !write_key(&pending.path, &content, expires) {
                break;
            }
            return Unlock::Ok;
        }
        shell.fail(STR_DOWNLOAD_FAILED, b"");
        Unlock::Failed
    }
}

/// {"device_id":..,"user_key":..,"license":<verbatim>}.
fn unlock_request(id: &[u8], user_key: &[u8], license: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    out.try_reserve(license.len() + 160).ok()?;
    let mut failed = false;
    let mut push = |out: &mut Vec<u8>, bytes: &[u8]| {
        if out.try_reserve(bytes.len()).is_err() {
            failed = true;
        } else {
            out.extend_from_slice(bytes);
        }
    };
    push(&mut out, b"{\"device_id\":");
    let _ = xp_core::json::write_string(id, |p| {
        push(&mut out, p);
        Ok::<_, core::convert::Infallible>(())
    });
    push(&mut out, b",\"user_key\":");
    let _ = xp_core::json::write_string(user_key, |p| {
        push(&mut out, p);
        Ok::<_, core::convert::Infallible>(())
    });
    push(&mut out, b",\"license\":");
    push(&mut out, license);
    push(&mut out, b"}");
    (!failed).then_some(out)
}

/// clearBookCache.
fn clear_book_cache(path: &Text) {
    let Some(cache) = crate::app::files::device::cache_path(path.bytes()) else {
        return;
    };
    if cache.is_empty() {
        return;
    }
    unsafe {
        if (IO.exists)(c(&cache)) && !(IO.remove_directory)(c(&cache)) {
            log(Log::CacheFailed, c(&cache), ptr::null(), 0);
        }
    }
    log(Log::CacheChecked, c(path), ptr::null(), 0);
}

/// library::markLibraryIndexDirty.
fn mark_library_dirty() {
    const WORDS: usize = if size_of::<usize>() == 4 { 56 } else { 128 };
    let mut storage = MaybeUninit::<[usize; WORDS]>::uninit();
    let p = storage.as_mut_ptr().cast();
    let mut dirty = ptr::null_mut();
    unsafe {
        let io = (IO.library)(p, &mut dirty);
        crate::library::builder::dirty(&*io, &mut *dirty, 1);
        (IO.library)(p, ptr::null_mut());
    }
}

// ---- Book key (bookkey::write) ------------------------------------------

#[repr(u8)]
enum KeyOperation {
    Begin = 0,
    End = 1,
    BorrowSecret = 2,
    ReleaseSecret = 3,
}
#[repr(C)]
struct Secret {
    state: *mut crate::hal::secret::Secret,
    services: crate::hal::secret::Services,
}
fn write_key(path: &Text, key: &[u8], expires: i64) -> bool {
    let Some(app) = app() else {
        return false;
    };
    let leaves = app.epub;
    let mut storage = [0usize; 24];
    let platform = storage.as_mut_ptr().cast();
    let mut services = MaybeUninit::<xp_core::book_io::key::Services>::uninit();
    let result = unsafe {
        (leaves.key_platform)(
            platform,
            KeyOperation::Begin as u8,
            path.wire(),
            services.as_mut_ptr().cast(),
        );
        let services = services.assume_init();
        let result = xp_core::book_io::key::write_with_secret(key, expires, &services, |out| {
            let mut secret = MaybeUninit::<Secret>::uninit();
            (leaves.key_platform)(
                platform,
                KeyOperation::BorrowSecret as u8,
                path.wire(),
                secret.as_mut_ptr().cast(),
            );
            let secret = secret.assume_init();
            let ok = crate::hal::secret::xp_hal_secret(secret.state, &secret.services, out);
            (leaves.key_platform)(
                platform,
                KeyOperation::ReleaseSecret as u8,
                path.wire(),
                ptr::null_mut(),
            );
            ok
        });
        (leaves.key_platform)(
            platform,
            KeyOperation::End as u8,
            abi::Text::from_bytes(b""),
            ptr::null_mut(),
        );
        result
    };
    if result == 2 {
        log(Log::WrapFailed, ptr::null(), ptr::null(), 0);
    }
    result == 0
}

// ---- LCP device enrolment (LcpDevice.cpp) -------------------------------

struct Enrolment<'a> {
    http: &'a mut Http,
    id: &'a mut Vec<u8>,
    encoded: [&'a [u8]; 4],
    request: Vec<u8>,
    response: Vec<u8>,
    status: i32,
    failed: bool,
}

unsafe extern "C" fn operation(ctx: *mut c_void, op: u32, n: usize, bytes: *mut u8) -> usize {
    let c = &mut *ctx.cast::<Enrolment>();
    let release = !native::bytes(IO.release_key).is_empty();
    let is = |o: Op| op == o as u32;
    let slice = |n: usize| -> &[u8] {
        if n == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(bytes, n)
        }
    };
    stores::device(|device| {
        if is(Op::Load) {
            usize::from(device.load())
        } else if is(Op::IdLen) {
            device.id.len()
        } else if is(Op::PrivateLen) {
            device.private.len()
        } else if is(Op::ExportId) {
            c.id.clear();
            if c.id.try_reserve_exact(device.id.len()).is_err() {
                c.failed = true;
            } else {
                c.id.extend_from_slice(&device.id);
            }
            0
        } else if is(Op::Keygen) {
            if release {
                (IO.keygen)(bytes)
            } else {
                0
            }
        } else if is(Op::AppendRequest) {
            if release {
                append(&mut c.request, slice(n), &mut c.failed);
            }
            0
        } else if is(Op::AppendPublic) {
            if release {
                let mut out = [0u8; 64];
                let len = (IO.encode)(bytes, n, out.as_mut_ptr(), out.len());
                append(&mut c.request, &out[..len], &mut c.failed);
            }
            0
        } else if is(Op::Post) {
            if !release || c.failed {
                return 0;
            }
            let url = native::bytes(IO.enroll_url);
            match c.http.post(url, &c.request) {
                Ok((r, body)) => {
                    c.status = r.status;
                    c.response = body;
                    usize::from(r.ok)
                }
                Err(_) => 0,
            }
        } else if is(Op::SetId) {
            if release {
                c.id.clear();
                append(c.id, slice(n), &mut c.failed);
                device.id.clear();
                append(&mut device.id, slice(n), &mut c.failed);
            }
            0
        } else if is(Op::SetPrivate) {
            if release {
                device.private.clear();
                append(&mut device.private, slice(n), &mut c.failed);
            }
            0
        } else if is(Op::Save) {
            usize::from(device.save())
        } else if is(Op::Forget) {
            device.id.clear();
            device.private.clear();
            0
        } else if is(Op::Private) {
            if n <= device.private.len() {
                core::ptr::copy_nonoverlapping(device.private.as_ptr(), bytes, n);
            }
            0
        } else if is(Op::Decode) {
            const CAPACITIES: [usize; 4] = [32, 12, 32, 16];
            let Some(input) = c.encoded.get(n) else {
                return 0;
            };
            (IO.decode)(input.as_ptr(), input.len(), bytes, CAPACITIES[n]) as usize
        } else if is(Op::Unwrap) {
            let args = bytes.cast::<*mut u8>();
            usize::from((IO.unwrap)(*args, *args.add(1), *args.add(2)))
        } else {
            0
        }
    })
}
fn append(out: &mut Vec<u8>, bytes: &[u8], failed: &mut bool) {
    if out.try_reserve(bytes.len()).is_err() {
        *failed = true;
    } else {
        out.extend_from_slice(bytes);
    }
}
unsafe extern "C" fn parse(ctx: *mut c_void, state: *mut lcp::Parse) -> bool {
    let c = &*ctx.cast::<Enrolment>();
    if native::bytes(IO.release_key).is_empty() {
        return false;
    }
    browse::json_strings(&c.response, |key, bytes| {
        lcp::xp_lcp_json(state, key, bytes.as_ptr(), bytes.len())
    })
}
unsafe extern "C" fn diagnostic(ctx: *mut c_void, event: u32) {
    let e = &*ctx.cast::<Enrolment>();
    match event {
        0 => log(Log::Keygen, ptr::null(), ptr::null(), 0),
        1 => log(Log::Enroll, ptr::null(), ptr::null(), e.status),
        2 => log(Log::Identity, ptr::null(), ptr::null(), 0),
        3 => {
            let mut id = Text::default();
            let _ = id.assign(e.id);
            log(Log::Enrolled, super::c(&id), ptr::null(), 0)
        }
        _ => {}
    }
}

fn services(enrolment: &mut Enrolment) -> lcp::Services {
    let release = native::bytes(unsafe { IO.release_key });
    lcp::Services {
        ctx: ptr::from_mut(enrolment).cast(),
        operation,
        parse,
        diagnostic: (!release.is_empty()).then_some(diagnostic as _),
        loaded: stores::device(|d| ptr::from_mut(&mut d.loaded)),
        release: release.as_ptr(),
        release_len: release.len(),
    }
}

impl Opds {
    /// lcpdevice::ensureEnrolled.
    fn enroll(&mut self, id: &mut Vec<u8>, not_enrollable: &mut bool, _: bool) -> bool {
        let release = !native::bytes(unsafe { IO.release_key }).is_empty();
        let http: *mut Http = &mut self.client().http;
        let mut enrolment = Enrolment {
            http: unsafe { &mut *http },
            id,
            encoded: [&[]; 4],
            request: Vec::new(),
            response: Vec::new(),
            status: 0,
            failed: false,
        };
        let api = services(&mut enrolment);
        unsafe {
            if release {
                lcp::xp_lcp_ensure(&api, not_enrollable)
            } else {
                lcp::xp_lcp_existing(&api, not_enrollable)
            }
        }
    }
    /// lcpdevice::forget.
    fn forget(&mut self) {
        let mut id = Vec::new();
        let http: *mut Http = &mut self.client().http;
        let mut enrolment = Enrolment {
            http: unsafe { &mut *http },
            id: &mut id,
            encoded: [&[]; 4],
            request: Vec::new(),
            response: Vec::new(),
            status: 0,
            failed: false,
        };
        let api = services(&mut enrolment);
        unsafe { lcp::xp_lcp_forget(&api) };
    }
    /// lcpdevice::unwrapContentKey.
    fn unwrap(&mut self, key: &browse::WrappedKey, out: &mut [u8; 32]) -> bool {
        let mut id = Vec::new();
        let http: *mut Http = &mut self.client().http;
        let mut enrolment = Enrolment {
            http: unsafe { &mut *http },
            id: &mut id,
            encoded: [&key.epk, &key.iv, &key.ct, &key.tag],
            request: Vec::new(),
            response: Vec::new(),
            status: 0,
            failed: false,
        };
        let api = services(&mut enrolment);
        unsafe { lcp::xp_lcp_unwrap(&api, out.as_mut_ptr()) }
    }
}
