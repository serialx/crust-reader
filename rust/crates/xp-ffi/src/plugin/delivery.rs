//! Replay a borrowed outbox line. Only the adopted token survives the line.
use super::*;
use crate::{json_slice::xp_json_slice_text, library::builder};
use drain::Transfer;

#[repr(u32)]
enum Template {
    Header,
    Destination,
    Body,
    Url,
    Message,
}
#[repr(u32)]
enum Op {
    Attempt,
    Headers,
    Sent,
    Release,
    Rejected,
    AcceptToken,
    Finish,
}
#[repr(u32)]
enum Install {
    Exists,
    RemoveBackup,
    Backup,
    Rename,
    Restore,
    RemoveTemp,
    Commit,
    RestoreError,
}

/// Toast leaves the expanded message in the outbox for the caller to draw.
pub(super) enum Outcome {
    Failed,
    Done,
    Toast,
}

#[repr(C)]
pub struct Delivery<'a> {
    inputs: &'a Inputs,
    auth_type: Span,
    auth_url: Span,
    metadata_file: *mut c_void,
    id: *mut c_void,
    pattern: *mut c_void,
    value: *mut c_void,
    minted: *mut c_void,
    delivery: Ops,
    install: Ops,
    count: usize,
    event_at: unsafe extern "C" fn(*mut c_void, usize) -> i32,
    select: unsafe extern "C" fn(*mut c_void, usize, i64, *mut bool, *mut bool) -> Span,
    pair: unsafe extern "C" fn(*mut c_void, bool, usize, *mut Span, *mut Span) -> bool,
    expand: unsafe extern "C" fn(*mut c_void, u32, usize) -> *mut c_void,
    replace: unsafe extern "C" fn(*mut c_void, usize, usize, Span),
    library: unsafe extern "C" fn(*mut c_void, *mut *mut u8) -> *const builder::LibraryIo,
}

struct Line<'a> {
    d: &'a Delivery<'a>,
    vars: Value<'a>,
    timestamp: Span,
    download: bool,
}

impl Delivery<'_> {
    unsafe fn op(&self, op: Op) -> u64 {
        self.delivery.simple(op as u32)
    }

    unsafe fn exchange(&self, kind: Transfer) -> i32 {
        drain::exchange(self.delivery.ctx, kind, &*self.inputs.files, self.minted)
    }

    pub(super) unsafe fn deliver(&self, raw: &[u8]) -> Outcome {
        // Malformed lines and removed subscriptions must not wedge an outbox.
        let Ok(doc) = legacy::parse(raw, false) else {
            return Outcome::Done;
        };
        let files = &*self.inputs.files;
        let ctx = self.delivery.ctx;
        xp_json_slice_text(View::new(doc.member(b"e")), self.value, files.append);
        let event = xp_plugin_event(Span::new(c_prefix((files.view)(self.value).bytes())));
        (files.release)(self.value);
        let Some(index) = (0..self.count).find(|&i| (self.event_at)(ctx, i) == event) else {
            return Outcome::Done;
        };
        let mut download = false;
        let mut toast = false;
        let ts = doc.member(b"ts").integer().unwrap_or(0);
        let timestamp = (self.select)(ctx, index, ts, &mut download, &mut toast);
        xp_json_slice_text(View::new(doc.member(b"id")), self.id, files.append);
        let vars = doc.member(b"vars");
        for field in [b"book", b"path"] {
            xp_json_slice_text(
                View::new(vars.member(field)),
                self.metadata_file,
                files.append,
            );
            if (files.view)(self.metadata_file).len != 0 {
                let suffix = b".meta.json";
                (files.append)(self.metadata_file, suffix.as_ptr(), suffix.len());
                if files.allowed(self.inputs.buffer, self.metadata_file, true) {
                    drain::fields(self.inputs, ctx, self.metadata_file, true);
                }
                break;
            }
        }
        (files.release)(self.metadata_file);
        let line = Line {
            d: self,
            vars,
            timestamp,
            download,
        };
        let mut status = line.request();
        if matches!(status, 401 | 403)
            && self.auth_type.bytes() == b"password"
            && self.auth_url.len != 0
            && line.mint()
        {
            xp_plugin_save_token(
                files,
                self.inputs.buffer,
                self.inputs.token_file,
                self.inputs.token_path,
                (files.view)(self.minted),
            );
            self.op(Op::AcceptToken);
            status = line.request();
        }
        let delivered = (200..300).contains(&status);
        if delivered && toast {
            line.expand(Template::Message, 0);
            return Outcome::Toast;
        }
        self.op(Op::Finish);
        if delivered {
            Outcome::Done
        } else {
            Outcome::Failed
        }
    }

    #[inline(never)]
    unsafe fn mark_library(&self) {
        #[cfg(not(feature = "app-test"))]
        crate::library::builder::mark_dirty();
        #[cfg(feature = "app-test")]
        {
            // Same aligned native context bound as the Home rebuild loan.
            const WORDS: usize = if size_of::<usize>() == 4 { 56 } else { 128 };
            let mut storage = MaybeUninit::<[usize; WORDS]>::uninit();
            let ptr = storage.as_mut_ptr().cast();
            let mut dirty = core::ptr::null_mut();
            let io = (self.library)(ptr, &mut dirty);
            builder::mark_fixture(&*io);
            (self.library)(ptr, core::ptr::null_mut());
        }
    }

    unsafe fn install(&self, status: i32, dest: Span) -> i32 {
        let file = |op: Install| self.install.simple(op as u32) != 0;
        if !(200..300).contains(&status) {
            file(Install::RemoveTemp);
            return status;
        }
        file(Install::RemoveBackup);
        let had = file(Install::Exists);
        if had && !file(Install::Backup) {
            file(Install::RemoveTemp);
            return -1;
        }
        if !file(Install::Rename) {
            file(Install::RemoveTemp);
            if had && !file(Install::Restore) {
                file(Install::RestoreError);
            }
            return -1;
        }
        file(Install::RemoveBackup);
        file(Install::Commit);
        if builder::book(dest.bytes()) {
            self.mark_library();
        }
        status
    }
}

impl Line<'_> {
    unsafe fn expand(&self, field: Template, index: usize) -> *mut c_void {
        let d = self.d;
        let f = &*d.inputs.files;
        let ctx = d.delivery.ctx;
        let output = (d.expand)(ctx, field as u32, index);
        let text = Text {
            ctx: output,
            view: f.view,
            replace: d.replace,
        };
        let sub = |key, value| xp_plugin_substitute(&text, key, value, false);
        sub(Span::new(b"{token}"), (f.view)(d.inputs.token));
        let (mut key, mut value) = (Span::new(&[]), Span::new(&[]));
        for metadata in [false, true] {
            let mut i = 0;
            while (d.pair)(ctx, metadata, i, &mut key, &mut value) {
                sub(key, value);
                i += 1;
            }
        }
        sub(Span::new(b"{event.ts}"), self.timestamp);
        sub(Span::new(b"{event.id}"), (f.view)(d.id));
        let mut cursor = 0;
        let mut name = View::new(self.vars);
        let mut entry = name;
        while crate::json_slice::xp_json_slice_pair(
            View::new(self.vars),
            &mut cursor,
            &mut name,
            &mut entry,
        ) {
            (f.append)(d.pattern, b"{event.".as_ptr(), 7);
            xp_json_slice_text(name, d.pattern, f.append);
            (f.append)(d.pattern, b"}".as_ptr(), 1);
            if let Some(n) = entry.value().integer() {
                (f.number)(d.value, n);
            } else {
                xp_json_slice_text(entry, d.value, f.append);
            }
            sub((f.view)(d.pattern), (f.view)(d.value));
            (f.release)(d.pattern);
            (f.release)(d.value);
        }
        output
    }

    unsafe fn headers(&self, auth: bool) {
        let s = &self.d.delivery;
        let count = (s.call)(s.ctx, Op::Headers as u32, auth as u64);
        for i in 0..count as usize {
            self.expand(Template::Header, i);
        }
    }

    unsafe fn mint(&self) -> bool {
        if self.d.op(Op::Attempt) == 0 {
            return false;
        }
        self.headers(true);
        self.expand(Template::Body, 0);
        self.expand(Template::Url, 0);
        let ok = self.d.exchange(Transfer::Mint) >= 0;
        self.d.op(Op::Release);
        ok
    }

    unsafe fn request(&self) -> i32 {
        self.headers(false);
        let status = self.send();
        self.d.op(Op::Release);
        status
    }

    unsafe fn send(&self) -> i32 {
        let d = self.d;
        let files = &*d.inputs.files;
        let dest = if self.download {
            let dest = self.expand(Template::Destination, 0);
            if !files.allowed(d.inputs.buffer, dest, false) {
                d.op(Op::Rejected);
                return 200; // Retrying cannot repair an unsafe destination.
            }
            Some((files.view)(dest))
        } else {
            None
        };
        if d.op(Op::Attempt) == 0 {
            return -1;
        }
        self.expand(Template::Body, 0);
        self.expand(Template::Url, 0);
        match dest {
            Some(path) => {
                let status = d.exchange(Transfer::Download);
                d.op(Op::Sent);
                d.install(status, path)
            }
            None => d.exchange(Transfer::Response),
        }
    }
}
