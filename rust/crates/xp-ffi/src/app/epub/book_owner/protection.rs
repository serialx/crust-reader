use super::{
    app_abi, log, package, zip::Archive, OpenError, Protection, ProtectionLoan, Text, XpEpubLeaves,
};
use crate::hal::secret;
use core::{
    ffi::c_void,
    mem::MaybeUninit,
    ptr::{self, NonNull},
};
use xp_core::{
    book::io::Sink,
    book_io::key,
    font::pressure::{self, Pressure},
};

mod book;
mod directory;
mod manifest;
mod name;
mod platform;
mod stream;
pub(super) use book::Book;
use book::{buffer, probe_heap, Error, CHUNK};

#[repr(u8)]
enum KeyOperation {
    Begin,
    End,
    BorrowSecret,
    ReleaseSecret,
}

struct Caches(*const c_void);
impl Pressure for Caches {
    fn free_default(&mut self) -> usize {
        0
    }
    fn render(&mut self) -> usize {
        unsafe { crate::font_runtime::release(self.0.cast(), 2) }
    }
    fn sd(&mut self) -> usize {
        unsafe { crate::font_runtime::release(self.0.cast(), 3) }
    }
    fn vector(&mut self) -> usize {
        #[cfg(feature = "vector-fonts")]
        return unsafe { crate::font_runtime::release(self.0.cast(), 4) };
        #[cfg(not(feature = "vector-fonts"))]
        0
    }
    fn shaping(&mut self) -> usize {
        unsafe { crate::font_runtime::release(self.0.cast(), 5) }
    }
}
fn reclaim(resources: &app_abi::Resources, leaves: &XpEpubLeaves) {
    let before = platform::largest_block();
    if before >= 64 * 1024 {
        return;
    }
    pressure::clear_all(&mut Caches(unsafe { resources.font_owner.get().cast() }));
    let mut heap = super::super::abi::XpEpubHeap {
        free_bytes: 0,
        largest_block: 0,
    };
    unsafe { (leaves.heap_snapshot)(&mut heap) };
    log::message(
        leaves,
        0,
        b"CPRO",
        format_args!(
            "Cache reclaim: max_block={} -> {}, free={}",
            before, heap.largest_block, heap.free_bytes
        ),
    );
}

fn error(message: &[u8]) -> OpenError {
    let mut text = Text::default();
    if text.assign(message).is_err() {
        OpenError::OutOfMemory
    } else {
        OpenError::Message(text)
    }
}

enum ProbeError {
    Memory,
    Manifest,
}

fn probe(
    resources: &'static app_abi::Resources,
    leaves: &'static XpEpubLeaves,
    path: &Text,
) -> Result<bool, ProbeError> {
    const MANIFEST: &[u8] = b"META-INF/encryption.xml";
    // Keep the native inline-file lifetime; lookup needs no remembered name.
    let mut storage = [0usize; if size_of::<usize>() == 4 { 3 } else { 8 }];
    let handle = NonNull::from(&mut storage).cast();
    let opened = unsafe { (leaves.protection_index)(handle.as_ptr(), 2, path.wire()) } != 0;
    let file = core::mem::ManuallyDrop::new(super::File {
        handle: Some(handle),
        leaves,
    });
    let found = if opened {
        Archive::contains_in_file(path, resources, leaves, &file, MANIFEST)
    } else {
        Ok(false)
    };
    // Destroy the inline file before propagating a refused scan buffer.
    unsafe {
        (leaves.protection_index)(handle.as_ptr(), 3, path.wire());
    }
    if !found.map_err(|()| ProbeError::Memory)? {
        return Ok(false);
    }
    let mut document =
        package::Document::new(leaves, package::Kind::Encryption, b"", 0, false, None)
            .map_err(|()| ProbeError::Manifest)?;
    unsafe extern "C" fn write(raw: *mut c_void, bytes: *const u8, length: usize) -> u8 {
        let doc = unsafe { &mut *raw.cast::<package::Document<'_, '_>>() };
        let diagnostics = package::diagnostics::services(doc.leaves);
        u8::from(
            doc.write(
                unsafe { core::slice::from_raw_parts(bytes, length) },
                &diagnostics,
            ) == length,
        )
    }
    let ok = unsafe {
        Archive::new(path, resources, leaves).stream(
            MANIFEST,
            512,
            false,
            write,
            (&mut document as *mut package::Document<'_, '_>).cast(),
        )
    };
    if !ok || !document.finish(&package::diagnostics::services(leaves)) {
        return Err(ProbeError::Manifest);
    }
    Ok(document.needs_protection())
}
struct Key([u8; 32]);
impl Drop for Key {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            unsafe { ptr::write_volatile(byte, 0) };
        }
    }
}
#[repr(C)]
struct Secret {
    state: *mut secret::Secret,
    services: secret::Services,
}
struct KeyPlatform<'a> {
    storage: [usize; 24],
    leaves: &'a XpEpubLeaves,
}
impl Drop for KeyPlatform<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.leaves.key_platform)(
                self.storage.as_mut_ptr().cast(),
                KeyOperation::End as u8,
                app_abi::Text::from_bytes(b""),
                ptr::null_mut(),
            )
        };
    }
}
fn read_key(leaves: &XpEpubLeaves, path: &Text, key: &mut Key, expires: &mut i64) -> usize {
    let mut platform = KeyPlatform {
        storage: [0; 24],
        leaves,
    };
    let mut services = MaybeUninit::<key::Services>::uninit();
    unsafe {
        (leaves.key_platform)(
            platform.storage.as_mut_ptr().cast(),
            KeyOperation::Begin as u8,
            path.wire(),
            services.as_mut_ptr().cast(),
        )
    };
    let services = unsafe { services.assume_init() };
    let result = unsafe {
        key::read_with_secret(key.0.as_mut_ptr(), expires, &services, |out| {
            let mut secret = MaybeUninit::<Secret>::uninit();
            (leaves.key_platform)(
                platform.storage.as_mut_ptr().cast(),
                KeyOperation::BorrowSecret as u8,
                path.wire(),
                secret.as_mut_ptr().cast(),
            );
            let secret = secret.assume_init();
            let ok = secret::xp_hal_secret(secret.state, &secret.services, out);
            if !ok {
                log::message(
                    leaves,
                    1,
                    b"DSEC",
                    format_args!("Device secret unavailable"),
                );
            }
            (leaves.key_platform)(
                platform.storage.as_mut_ptr().cast(),
                KeyOperation::ReleaseSecret as u8,
                path.wire(),
                ptr::null_mut(),
            );
            ok
        })
    };
    if result < 0 {
        log::with_tail(
            leaves,
            1,
            b"BKEY",
            format_args!("Key not wrapped by this device or tampered: "),
            &[path.bytes()],
        );
        0
    } else {
        result as usize
    }
}

impl Protection {
    pub(super) fn open(
        resources: &'static app_abi::Resources,
        leaves: &'static XpEpubLeaves,
        path: &Text,
    ) -> Result<Self, OpenError> {
        let mut heap = super::super::abi::XpEpubHeap {
            free_bytes: 0,
            largest_block: 0,
        };
        unsafe { (leaves.heap_snapshot)(&mut heap) };
        log::message(
            leaves,
            2,
            b"CPRO",
            format_args!(
                "open: free={} max_block={}",
                heap.free_bytes, heap.largest_block
            ),
        );
        match probe(resources, leaves, path) {
            Ok(false) => return Ok(Self::Plain),
            Err(ProbeError::Memory) => return Err(OpenError::ScanMemory),
            Err(ProbeError::Manifest) => {
                log::message(
                    leaves,
                    1,
                    b"CPRO",
                    format_args!("Cannot read encryption manifest"),
                );
                return Err(error(b"cannot read encryption manifest"));
            }
            Ok(true) => {}
        }
        reclaim(resources, leaves);
        // Keep the index file open through the key read and loan decision.
        platform::with_index(path, |index| {
            let mut book = match index {
                Ok(book) => book,
                Err(Error::Plain) => return Ok(Self::Plain),
                Err(Error::Memory) => return Err(error(b"out of memory")),
                Err(Error::Index) => {
                    log::message(
                        leaves,
                        1,
                        b"CPRO",
                        format_args!("Cannot index protected container"),
                    );
                    return Err(error(b"cannot index protected content"));
                }
                Err(e) => {
                    log::with_tail(
                        leaves,
                        1,
                        b"CPRO",
                        format_args!("Manifest open failed: "),
                        &[e.message().to_bytes()],
                    );
                    return Err(error(b"cannot open protected content"));
                }
            };
            let mut key = Key([0; 32]);
            let mut expires = 0;
            let length = read_key(leaves, path, &mut key, &mut expires);
            if length == 0 {
                return Err(error(b"no content key for this book"));
            }
            book.install(&key.0[..length]);
            match crate::book_io::loan(expires, || {
                // SAFETY: the reader owns the time services for the entire check.
                unsafe { super::super::persistence::now(leaves) }
            }) {
                0 => {}
                1 => return Err(error(b"loan date unverified")),
                _ => return Err(error(b"access expired")),
            }
            book.source = Some(platform::Source::new(path).ok_or_else(|| error(b"out of memory"))?);
            Ok(Self::Encrypted(ProtectionLoan { book, leaves }))
        })
    }
}

impl ProtectionLoan {
    pub(super) fn encrypted(&self, path: &[u8]) -> bool {
        self.book.encrypted(path)
    }
    pub(super) fn size(&self, path: &[u8]) -> u32 {
        self.book.size(path)
    }
}

pub(super) unsafe fn stream(
    loan: &ProtectionLoan,
    resources: &app_abi::Resources,
    path: &[u8],
    sink: Sink,
    context: *mut c_void,
    scratch: Option<&mut super::ChapterScratch>,
) -> bool {
    let Some(file) = loan
        .book
        .source
        .as_ref()
        .and_then(platform::Source::prepare)
    else {
        return false;
    };
    reclaim(resources, loan.leaves);
    // SAFETY: the stream caller lends the sink and context until return.
    let result = unsafe { platform::read(&loan.book, &file, path, sink, context) };
    if matches!(result, Err(Error::Setup | Error::Stream)) {
        if let Some(scratch) = scratch {
            scratch.memory_failure = true;
        }
    }
    result.is_ok()
}

#[cfg(feature = "chapter-test")]
#[path = "../test_support/protection.rs"]
mod test_support;
