//! Book acquisition: plain downloads (downloadBook), LCP fulfilment and the
//! passphrase unlock (downloadLcpBook, requestLcpUnlock, startLcpUnlock,
//! promptLcpPassphrase) and the device enrolment of LcpDevice.cpp.
use super::requests::{self, ShellDownloads};
use super::*;
use crate::web_jobs::lcp::{self, Op};
use core::ffi::c_void;

const STAGING_DIR: &CStr = c"/.crosspoint/tmp";
const STAGING_FILE: &[u8] = b"/.crosspoint/tmp/opds-download.epub";
const MAX_LICENSE_BYTES: usize = 256 * 1024;
const LICENSE_TYPE: &[u8] = b"application/vnd.readium.lcp.license.v1.0+json";
/// StreamingJsonParser::MAX_NESTING.
const MAX_NESTING: usize = 32;

/// A fulfilled LCP book awaiting its passphrase.
pub(super) struct Pending {
    license: Box<License>,
    text: Vec<u8>,
    path: Text,
}

use xp_core::opds::license::{decode, License};

enum Unlock {
    Ok,
    WrongPassphrase,
    Failed,
}

/// The shell's result for a DownloadError number.
fn download_result(code: u32) -> Download {
    match code {
        0 => Download::Ok,
        1 => Download::HttpError,
        2 => Download::FileError,
        3 => Download::Aborted,
        4 => Download::Unauthorized,
        _ => Download::RequestTooLarge,
    }
}

/// The resolved request and file names of one book download.
struct Plan {
    url: Vec<u8>,
    filename: Text,
    path: Text,
    url_text: Text,
    server_name: bool,
}

impl Opds {
    /// downloadBook.
    pub(super) fn download_book(&mut self, shell: &Shell<Self>, book: details::Book) {
        if book.lcp {
            self.download_lcp(shell, book);
            return;
        }
        self.run_download(shell, book);
    }

    /// downloadBook up to the transfer. Returns None after reporting a failure.
    #[inline(never)]
    fn plan_download(&mut self, shell: &Shell<Self>, book: &details::Book) -> Option<Plan> {
        if !shell.begin_download(book.title.bytes()) {
            shell.fail(STR_MEMORY_ERROR, b"");
            return None;
        }
        let Some(mut url) = self
            .feed_url()
            .and_then(|feed| self.resolve(&feed, book.href.bytes()))
        else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return None;
        };
        if book.indirect {
            match self.client().indirect(&url) {
                Ok((resolved, _)) => url = resolved,
                Err(e) => {
                    shell.fail(
                        if e == crate::opds::Error::Allocation {
                            STR_MEMORY_ERROR
                        } else {
                            STR_OPDS_NOT_A_BOOK
                        },
                        b"",
                    );
                    return None;
                }
            }
        }
        let Some(filename) = self.destination(book.author.bytes(), book.title.bytes()) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return None;
        };
        let format = browse::FilenameFormat::from_setting(unsafe { *servers::xp_servers_format() });
        let server_name =
            format == browse::FilenameFormat::ServerFilename && sd::ensure(STAGING_DIR);
        let Ok(path) = Text::copy(if server_name {
            STAGING_FILE
        } else {
            filename.bytes()
        }) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return None;
        };
        let Ok(url_text) = Text::copy(&url) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return None;
        };
        Some(Plan {
            url,
            filename,
            path,
            url_text,
            server_name,
        })
    }

    #[inline(never)]
    fn run_download(&mut self, shell: &Shell<Self>, book: details::Book) {
        // URL, indirect acquisition and file names are resolved in their
        // own frame, which returns before the transfer starts.
        // The book stays allocated until the download ends, as before the split.
        let Some(mut plan) = self.plan_download(shell, &book) else {
            return;
        };
        native::downloading(&plan.url_text, &plan.path);
        self.release(shell);

        let mut disposition = Text::default();
        let disposition_out = plan.server_name.then_some(&mut disposition);
        let Some(code) = self.transfer_book(shell, &plan.url, &plan.path, disposition_out) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let result = download_result(code);
        self.store_download(shell, result, &disposition, &mut plan);
    }

    /// The server file name rename, EPUB check and the final status.
    #[inline(never)]
    fn store_download(
        &self,
        shell: &Shell<Self>,
        mut result: Download,
        disposition: &Text,
        plan: &mut Plan,
    ) {
        let Plan {
            url,
            filename,
            path,
            server_name,
            ..
        } = plan;
        if result == Download::Ok && *server_name {
            let mut name = Vec::new();
            match browse::server_filename(disposition.bytes(), url, &mut name) {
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
                    *filename = renamed;
                }
                Ok(false) => {}
                Err(_) => {
                    shell.fail(STR_MEMORY_ERROR, b"");
                    return;
                }
            }
            let staged = file_name(path);
            if !sd::replace(staged, file_name(filename)) {
                native::move_failed(filename);
                sd::remove(staged);
                result = Download::FileError;
            }
        }
        if result == Download::Ok && !self.verify(shell, filename) {
            return;
        }
        shell.finish_download(result, b"");
    }

    /// The book transfer with its one sign-in retry. None means an
    /// allocation failed.
    #[inline(always)]
    fn transfer_book(
        &mut self,
        shell: &Shell<Self>,
        url: &[u8],
        path: &Text,
        disposition: Option<&mut Text>,
    ) -> Option<u32> {
        let Opds {
            client, account, ..
        } = self;
        let client = client.as_mut().expect("client exists after enter");
        let mut downloads = ShellDownloads {
            shell,
            dest: path.bytes(),
            disposition,
        };
        requests::download_book(client, account, url, &mut downloads).ok()
    }

    /// verifyAndRegisterEpub.
    fn verify(&self, shell: &Shell<Self>, filename: &Text) -> bool {
        let path = file_name(filename);
        let magic = storage::magic(path);
        if magic != *b"PK\x03\x04" {
            native::xp_opds_not_epub(u32::from_be_bytes(magic));
            sd::remove(path);
            shell.fail(STR_OPDS_NOT_A_BOOK, b"");
            return false;
        }
        clear_book_cache(filename);
        crate::library::builder::mark_dirty();
        true
    }

    /// downloadLcpBook.
    #[inline(never)]
    fn download_lcp(&mut self, shell: &Shell<Self>, book: details::Book) {
        if !shell.begin_download(book.title.bytes()) {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        let Some(license_url) = self
            .feed_url()
            .and_then(|feed| self.resolve(&feed, book.href.bytes()))
        else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        let mut text = Vec::new();
        let response =
            http_opds::fetch_license(self.client(), &license_url, MAX_LICENSE_BYTES, &mut text);
        let (ok, status) = match response {
            Ok(r) => (r.ok, r.status),
            Err(crate::opds::Error::Allocation) => {
                shell.fail(STR_MEMORY_ERROR, b"");
                return;
            }
            Err(_) => (false, 0),
        };
        if !ok || text.is_empty() {
            log(Log::LicenseFailed, ptr::null(), ptr::null(), status);
            shell.fail(STR_FETCH_FEED_FAILED, b"");
            return;
        }
        // SAFETY: initialize the sole owner before publishing it to Pending.
        let Some(mut license) = (unsafe {
            crate::app::stable_owner::allocate(|p: *mut License| p.write(License::default()))
        }) else {
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        };
        match License::parse(&text) {
            Ok(parsed) => *license = parsed,
            Err(error) => {
                let message = match error {
                    xp_core::opds::Error::Invalid => STR_OPDS_NOT_A_BOOK,
                    xp_core::opds::Error::Allocation => STR_MEMORY_ERROR,
                };
                shell.fail(message, b"");
                return;
            }
        }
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
            .map(|p| p.license.provider.as_slice())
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
        if !shell.set_status_id(STR_LCP_PASSPHRASE) {
            self.lcp = None;
            shell.fail(STR_MEMORY_ERROR, b"");
            return;
        }
        shell.request(false);
        let hint = self
            .lcp
            .as_ref()
            .map(|p| p.license.hint.as_slice())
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
            self.lcp = None;
            shell.fail(STR_MEMORY_ERROR, b"");
        }
    }

    /// The passphrase keyboard returned.
    #[inline(never)]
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
                if let Some(p) = self.lcp.as_ref().map(|p| p.license.provider.as_slice()) {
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
        if !shell.set_status_id(STR_LOADING) {
            self.lcp = None;
            shell.fail(STR_MEMORY_ERROR, b"");
            return Unlock::Failed;
        }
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
        if !stores::device(|d| d.ensure_loaded()) {
            shell.fail(STR_MEMORY_ERROR, b"");
            return Unlock::Failed;
        }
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
                shell.fail(STR_MEMORY_ERROR, b"");
                return Unlock::Failed;
            };
            let (ok, status, response) = match self.client().http.post(unlock_url, &request) {
                Ok((r, body)) => (r.ok, r.status, body),
                Err(crate::opds::Error::Allocation) => {
                    shell.fail(STR_MEMORY_ERROR, b"");
                    return Unlock::Failed;
                }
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
    let name = file_name(&cache);
    if sd::exists(name) && !sd::clear_directory(name) {
        native::cache_failed(&cache);
    }
    native::cache_checked(path);
}

// ---- Book key (bookkey::write) ------------------------------------------

fn write_key(path: &Text, key: &[u8], expires: i64) -> bool {
    let result = crate::app::web_key::write(path.wire(), key, expires);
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
                let mut out = [0u8; 44];
                let encoded = public_key_text(slice(n), &mut out);
                append(&mut c.request, encoded, &mut c.failed);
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
            // SAFETY: xp_lcp_unwrap supplies the matching disjoint portion of decoded.
            decode(input, core::slice::from_raw_parts_mut(bytes, CAPACITIES[n]))
                .unwrap_or(usize::MAX)
        } else if is(Op::Unwrap) {
            let args = bytes.cast::<*mut u8>();
            usize::from((IO.unwrap)(*args, *args.add(1), *args.add(2)))
        } else {
            0
        }
    })
}
/// AppendPublic always supplies 32 bytes. Preserve Arduino base64::encode's
/// two fallible buffers and release both before growing the request. A failed
/// scratch allocation returns "-FAIL-", a failed String allocation returns "".
fn public_key_text<'a>(key: &[u8], out: &'a mut [u8; 44]) -> &'a [u8] {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    if key.len() != 32 {
        return &[];
    }
    let mut encoded = Vec::new();
    if encoded.try_reserve_exact(45).is_err() {
        return b"-FAIL-";
    }
    let mut bits = 0u16;
    let mut count = 0;
    for &byte in key {
        bits = (bits << 8) | u16::from(byte);
        count += 8;
        while count >= 6 {
            count -= 6;
            encoded.push(DIGITS[usize::from((bits >> count) & 63)]);
        }
    }
    encoded.extend_from_slice(&[DIGITS[usize::from((bits << 2) & 63)], b'=', 0]);
    let mut text = Vec::new();
    if text.try_reserve_exact(48).is_err() {
        return &[];
    }
    text.extend_from_slice(&encoded);
    drop(encoded);
    out.copy_from_slice(&text[..44]);
    out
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
