//! CatalogActivity::downloadFile on the existing Rust HTTP owner. The
//! request is the one HttpDownloader::downloadToFile and postToFile build:
//! same kind, fields, client and file storage, and the same leaves.
use super::{physical, Download, Screen, Shell, Transfer, PHYSICAL};
use crate::app::epub::manual_sync::XP_READER_SYNC;
use crate::http_transfer::{
    abi::{Bytes, Consumer, Kind, NativeText, Request},
    text::{self, Pool, Text},
    xp_http_transfer_retire_n5_n6_c2_c4_b2 as transfer,
};
use core::{ffi::c_void, mem::MaybeUninit, ptr};
use xp_ui::catalog::network::{self, Command, Event};

struct Context<'a, 'p, S: Screen> {
    shell: &'a Shell<S>,
    headers: &'a [(&'a [u8], &'a [u8])],
    name: Text<'p>,
    value: Text<'p>,
}
unsafe extern "C" fn header_at<S: Screen>(
    p: *mut c_void,
    index: usize,
    name: *mut NativeText,
    value: *mut NativeText,
) {
    let c = &mut *p.cast::<Context<S>>();
    let (k, v) = c.headers[index];
    c.name.assign(Bytes::from_slice(k));
    c.value.assign(Bytes::from_slice(v));
    *name = c.name.native();
    *value = c.value.native();
}
unsafe extern "C" fn progress<S: Screen>(p: *mut c_void, bytes: usize, total: usize) {
    let c = &*p.cast::<Context<S>>();
    c.shell.progress(bytes, total);
}

#[repr(C, align(8))]
struct Storage([usize; physical::TRANSFER_WORDS]);

#[inline(never)]
pub(super) fn run<S: Screen>(shell: &Shell<S>, mut t: Transfer<'_>) -> Download {
    let command = shell
        .model
        .with(|m| network::next(Some(&mut m.state), Event::Prepare));
    // Rebuildable SD-font caches can hold tens of KB the TLS session needs
    // for a multi-MB file; release them up front and refuse to start below
    // the floor.
    if command == Command::ReleaseCaches {
        shell.release_font_caches();
    }
    shell.last_status.set(0);
    let heap = |largest| unsafe { (PHYSICAL.heap)(largest) };
    let mut command = network::next(None, Event::FreeHeap(heap(0)));
    if command == Command::CheckBlock {
        command = network::next(
            None,
            Event::LargestBlock {
                bytes: heap(1),
                post: t.post.is_some(),
            },
        );
    }
    if command == Command::None {
        let mut line = [0u8; 72];
        let mut w = super::Writer::new(&mut line);
        w.bytes(b"Low heap for download (");
        w.number(heap(0));
        w.bytes(b" free, ");
        w.number(heap(1));
        w.bytes(b" max block)");
        let n = w.at;
        shell.log_error(&line[..n]);
        return Download::HttpError;
    }
    let result = unsafe { send(shell, &mut t, command == Command::Post) };
    if network::next(None, Event::GetResult(result)) == Command::ReadStatus {
        shell.last_status.set(shell.status_value.get());
    }
    Download::from_code(result)
}

#[inline(never)]
unsafe fn send<S: Screen>(shell: &Shell<S>, t: &mut Transfer<'_>, post: bool) -> u32 {
    let leaves = &*(XP_READER_SYNC.http)();
    let slots = text::slots::<8>();
    let pool = Pool::new(&*leaves.text, &slots);
    let mut context = Context::<S> {
        shell,
        headers: if post { &[] } else { t.headers },
        name: pool.empty(),
        value: pool.empty(),
    };
    let consumer = Consumer {
        context: ptr::addr_of_mut!(context).cast(),
        header_count: context.headers.len(),
        header_at: header_at::<S>,
        sink: None,
        progress: Some(progress::<S>),
    };
    let url = pool.copy(Bytes::from_slice(t.url));
    let dest = pool.copy(Bytes::from_slice(t.dest));
    let (user, password) = if post {
        (None, None)
    } else {
        (
            Some(pool.copy(Bytes::from_slice(t.user))),
            Some(pool.copy(Bytes::from_slice(t.password))),
        )
    };
    let (body, kind) = match t.post {
        Some((body, kind)) => (
            Some(pool.copy(Bytes::from_slice(body))),
            Some(pool.copy(Bytes::from_slice(kind))),
        ),
        None => (None, None),
    };
    let native = |text: &Option<Text<'_>>| text.as_ref().map_or(NativeText::EMPTY, Text::native);
    let mut storage = MaybeUninit::<Storage>::uninit();
    let mut lent = physical::Transfer {
        client: ptr::null_mut(),
        file: ptr::null_mut(),
    };
    let disposition = !post && t.disposition.is_some();
    (PHYSICAL.transfer_init)(
        storage.as_mut_ptr().cast(),
        &mut lent,
        u8::from(disposition),
    );
    let mut status = shell.status_value.get();
    let mut redirected = shell.last_redirected.get();
    let request = Request {
        kind: if post { Kind::PostFile } else { Kind::Download },
        url: url.native(),
        username: native(&user),
        password: native(&password),
        bearer: NativeText::EMPTY,
        accept: NativeText::EMPTY,
        accept_language: NativeText::EMPTY,
        body: native(&body),
        content_type: native(&kind),
        destination: dest.native(),
        form_response: ptr::null_mut(),
        consumer: &consumer,
        cancel_flag: shell.cancel.get(),
        status_output: ptr::null_mut(),
        last_status: &mut status,
        last_redirected: &mut redirected,
        capture_error_body: false,
        downgrade_redirects: false,
        client_storage: lent.client,
        file_storage: lent.file,
    };
    let result = transfer(&request, leaves);
    shell.status_value.set(status);
    shell.last_redirected.set(redirected);
    if disposition {
        if let Some(out) = t.disposition.as_deref_mut() {
            let value = (PHYSICAL.transfer_disposition)(storage.as_ptr().cast());
            let _ = out.assign(value.slice());
        }
    }
    (PHYSICAL.transfer_destroy)(storage.as_mut_ptr().cast());
    // Keep release order without a six-text tuple on the transfer stack.
    // dest, url and context then drop in reverse declaration order.
    drop(body);
    drop(kind);
    drop(user);
    drop(password);
    result
}

// Same file GET as HttpDownloader. Manifest redirects must stay on TLS.
// The caller owns the cancel flag and progress receiver through transfer.
#[inline(never)]
pub(in crate::app) unsafe fn font_get(
    screen: &crate::app::updates::Screen,
    url: &[u8],
    dest: &[u8],
    asset: bool,
) -> u32 {
    unsafe extern "C" fn progress(p: *mut c_void, n: usize, total: usize) {
        (&*p.cast::<crate::app::updates::Screen>()).pump(n as u32, total as u32)
    }
    let consumer = Consumer {
        context: ptr::from_ref(screen).cast_mut().cast(),
        header_count: 0,
        header_at: no_headers,
        sink: None,
        progress: asset.then_some(progress),
    };
    update_get(
        &consumer,
        url,
        dest,
        Kind::Download,
        if asset {
            screen.cancel.as_ptr()
        } else {
            ptr::null()
        },
        asset,
    )
}

pub(in crate::app) unsafe extern "C" fn ota_fetch(
    owner: *mut c_void,
    release: bool,
    sink: crate::ota::Sink,
    ctx: *mut c_void,
) -> bool {
    extern "C" {
        fn xp_update_ota_url(p: *mut c_void, release: bool) -> *const core::ffi::c_char;
    }
    struct Receiver(crate::ota::Sink, *mut c_void);
    unsafe extern "C" fn receive(p: *mut c_void, b: Bytes) -> bool {
        let r = &*p.cast::<Receiver>();
        (r.0)(r.1, b.data, b.length)
    }
    let url = core::ffi::CStr::from_ptr(xp_update_ota_url(owner, release));
    let mut r = Receiver(sink, ctx);
    let consumer = Consumer {
        context: ptr::from_mut(&mut r).cast(),
        header_count: 0,
        header_at: no_headers,
        sink: Some(receive),
        progress: None,
    };
    update_get(
        &consumer,
        url.to_bytes(),
        b"",
        Kind::Fetch,
        ptr::null(),
        false,
    ) == 0
}
unsafe extern "C" fn no_headers(_: *mut c_void, _: usize, _: *mut NativeText, _: *mut NativeText) {}

#[inline(never)]
unsafe fn update_get(
    consumer: &Consumer,
    url: &[u8],
    dest: &[u8],
    kind: Kind,
    cancel_flag: *const bool,
    downgrade_redirects: bool,
) -> u32 {
    let leaves = &*(XP_READER_SYNC.http)();
    let slots = text::slots::<4>();
    let pool = Pool::new(&*leaves.text, &slots);
    let url = pool.copy(Bytes::from_slice(url));
    let dest = pool.copy(Bytes::from_slice(dest));
    let user = pool.empty();
    let password = pool.empty();
    let mut storage = MaybeUninit::<Storage>::uninit();
    let mut lent = physical::Transfer {
        client: ptr::null_mut(),
        file: ptr::null_mut(),
    };
    (PHYSICAL.transfer_init)(storage.as_mut_ptr().cast(), &mut lent, 0);
    let mut status = 0;
    let mut redirected = false;
    let request = Request {
        kind,
        url: url.native(),
        destination: dest.native(),
        username: user.native(),
        password: password.native(),
        consumer,
        cancel_flag,
        last_status: &mut status,
        last_redirected: &mut redirected,
        downgrade_redirects,
        client_storage: lent.client,
        file_storage: lent.file,
        ..core::mem::zeroed()
    };
    let result = transfer(&request, leaves);
    (PHYSICAL.transfer_destroy)(storage.as_mut_ptr().cast());
    result
}
