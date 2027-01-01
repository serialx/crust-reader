//! Run the application's actual redirect and file policy over the board
//! transport. Only native strings, file handles and the radio are fixtures.
#![allow(unexpected_cfgs)]
#[allow(unused_imports, dead_code, clippy::all)]
#[rustfmt::skip]
#[path = "../../../rust/crates/xp-ffi/src/http_transfer/mod.rs"]
mod application;
use application::abi::*;
use crust_board::http::{self, Sink};
use std::{
    ffi::{c_char, c_void, CStr},
    io::BufRead,
    process::{Command, Stdio},
    ptr,
    time::Instant,
};
mod support;
use support::Local;

fn text(v: &mut Vec<u8>) -> MutableText {
    MutableText {
        native_string: ptr::from_mut(v).cast(),
        data: v.as_mut_ptr(),
        length: v.len(),
        capacity: v.capacity(),
    }
}
unsafe extern "C" fn initialize(storage: *mut TextStorage, n: usize, out: *mut MutableText) {
    // SAFETY: The text pool lends aligned storage until release.
    let v = storage.cast::<Vec<u8>>();
    const {
        assert!(
            size_of::<TextStorage>() >= size_of::<Vec<u8>>()
                && align_of::<TextStorage>() >= align_of::<Vec<u8>>()
        )
    };
    unsafe {
        v.write(vec![0; n]);
        out.write(text(&mut *v))
    };
}
unsafe extern "C" fn resize(s: *mut MutableText, n: usize) {
    // SAFETY: initialized and exclusively leased by the caller.
    let v = unsafe { &mut *(*s).native_string.cast::<Vec<u8>>() };
    v.resize(n, 0);
    unsafe { s.write(text(v)) };
}
unsafe extern "C" fn release(s: *mut MutableText) {
    // SAFETY: exactly once for each successful initialize.
    unsafe { ptr::drop_in_place((*s).native_string.cast::<Vec<u8>>()) };
}

#[derive(Default)]
struct Client {
    request: http::Request,
    response: http::Response,
    during: *const http::Response,
}
unsafe extern "C" fn acquire(c: *mut c_void, url: NativeText) -> bool {
    // SAFETY: the transfer exclusively borrows the fixture and URL.
    unsafe {
        (*c.cast::<Client>())
            .request
            .begin(url.bytes.slice())
            .is_ok()
    }
}
unsafe extern "C" fn add(c: *mut c_void, key: NativeText, value: NativeText) {
    // SAFETY: both strings are valid through this call.
    unsafe {
        (*c.cast::<Client>())
            .request
            .headers
            .field(key.bytes.slice(), value.bytes.slice())
            .unwrap()
    }
}
unsafe extern "C" fn header(
    c: *mut c_void,
    name: *const c_char,
    storage: *mut TextStorage,
    out: *mut MutableText,
) {
    // SAFETY: nested header calls borrow the response only during chunk,
    // otherwise the completed response is owned by the fixture.
    let c = unsafe { &*c.cast::<Client>() };
    let response = unsafe { c.during.as_ref() }.unwrap_or(&c.response);
    let field = response
        .field(unsafe { CStr::from_ptr(name) }.to_bytes())
        .unwrap_or_default();
    unsafe {
        initialize(storage, field.len(), out);
        (*out)
            .data
            .copy_from_nonoverlapping(field.as_ptr(), field.len())
    }
}
fn facts(r: &http::Response) -> Facts {
    let f = r.facts;
    Facts {
        status: f.status,
        length: f.length,
        known_length: f.known_length,
        aborted: f.aborted,
        complete: f.complete,
    }
}
struct Incoming<'a>(*mut Client, &'a Callbacks);
impl Sink for Incoming<'_> {
    fn chunk(&mut self, b: &[u8], response: &http::Response) -> http::Result<()> {
        // SAFETY: send moved both fields out of the fixture for the callback.
        let keep = unsafe {
            (*self.0).during = response;
            let ok = (self.1.chunk)(self.1.context, Bytes::from_slice(b), &facts(response));
            (*self.0).during = ptr::null();
            ok
        };
        if keep {
            Ok(())
        } else {
            Err(http::Error::Storage)
        }
    }
}
unsafe extern "C" fn send(
    c: *mut c_void,
    method: *const c_char,
    _: Bytes,
    callbacks: *const Callbacks,
    out: *mut Facts,
) -> i32 {
    let c = c.cast::<Client>();
    // SAFETY: all inputs and outputs are on the calling transfer's stack.
    let request = unsafe { std::mem::take(&mut (*c).request) };
    let mut reply = http::Response::default();
    let method = unsafe { CStr::from_ptr(method) }.to_str().unwrap();
    let mut sink = Incoming(c, unsafe { &*callbacks });
    let _ = request.send(
        &mut Local(Instant::now()),
        method,
        &[],
        &mut sink,
        &mut reply,
    );
    let status = reply.facts.status;
    unsafe {
        out.write(facts(&reply));
        (*c).response = reply
    };
    status
}

struct Card {
    capacity: usize,
    data: Vec<u8>,
}
unsafe extern "C" fn write(f: *mut c_void, b: Bytes) -> usize {
    // SAFETY: file and incoming bytes live until this call returns.
    let file = unsafe { &mut *f.cast::<Card>() };
    let n = (file.capacity - file.data.len()).min(b.length);
    file.data.extend_from_slice(unsafe { &b.slice()[..n] });
    n
}
extern "C" fn configure(_: *mut c_void, _: *const Configuration) {}
extern "C" fn close(_: *mut c_void) {}
extern "C" fn open(_: *mut c_void, _: NativeText) -> bool {
    true
}
extern "C" fn finish(_: *mut c_void, _: bool) {}
extern "C" fn remove(_: NativeText) -> bool {
    true
}
extern "C" fn replace(_: NativeText, _: NativeText) -> bool {
    true
}
extern "C" fn current(_: *mut i32) -> i32 {
    0
}
extern "C" fn power(_: i32) -> i32 {
    0
}
extern "C" fn emit(_: Diagnostic, _: Bytes, _: Bytes, _: usize, _: usize) {}
extern "C" fn none(_: *mut c_void, _: usize, _: *mut NativeText, _: *mut NativeText) {}
fn download(port: u16, case: &str, capacity: usize) -> (u32, Vec<u8>) {
    let mut client = Client::default();
    let mut file = Card {
        capacity,
        data: Vec::new(),
    };
    let sdk = SdkLeaves {
        acquire,
        release: close,
        configure,
        add_header: add,
        send,
        response_header: header,
    };
    let files = FileLeaves {
        open_write: open,
        write,
        close: finish,
        remove,
        replace,
    };
    let leaves = Leaves {
        sdk: &sdk,
        file: &files,
        radio: &RadioLeaves {
            get_ps: current,
            set_ps: power,
        },
        text: &TextLeaves {
            initialize,
            resize,
            release,
        },
        diagnostics: &Diagnostics { emit },
    };
    let url = format!("http://localhost:{port}/{case}");
    let empty = NativeText::EMPTY;
    let consumer = Consumer {
        context: ptr::null_mut(),
        header_count: 0,
        header_at: none,
        sink: None,
        progress: None,
    };
    let request = Request {
        kind: Kind::Download,
        url: NativeText {
            bytes: Bytes::from_slice(url.as_bytes()),
            ..empty
        },
        destination: NativeText {
            bytes: Bytes::from_slice(b"/fixture"),
            ..empty
        },
        username: empty,
        password: empty,
        bearer: empty,
        accept: empty,
        accept_language: empty,
        body: empty,
        content_type: empty,
        form_response: ptr::null_mut(),
        consumer: &consumer,
        cancel_flag: ptr::null(),
        status_output: ptr::null_mut(),
        last_status: ptr::null_mut(),
        last_redirected: ptr::null_mut(),
        capture_error_body: false,
        downgrade_redirects: false,
        client_storage: ptr::from_mut(&mut client).cast(),
        file_storage: ptr::from_mut(&mut file).cast(),
    };
    // SAFETY: all descriptors and their backing data outlive the synchronous call.
    let result = unsafe { application::xp_http_transfer_retire_n5_n6_c2_c4_b2(&request, &leaves) };
    (result, file.data)
}
#[test]
fn redirect_loop_reset_and_full_card() {
    let mut peer = Command::new("python3.13")
        .arg("tests/transfers.py")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut port = String::new();
    std::io::BufReader::new(peer.stdout.take().unwrap())
        .read_line(&mut port)
        .unwrap();
    let port = port.trim().parse().unwrap();
    assert_eq!(download(port, "redirect", 10), (1, vec![]));
    assert_eq!(download(port, "reset", 10), (0, b"book".to_vec()));
    assert_eq!(download(port, "full", 2), (2, b"bo".to_vec()));
    assert!(peer.wait().unwrap().success());
}
