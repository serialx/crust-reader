// SAFETY(unsafe_code): Borrow native HAL files and wolfSSL buffers and own the Epub.cpp adapter handle.
//! HAL files, SDK path identity, diagnostics and CBC are native services.
//! No native object is moved after its constructor returns.
extern crate alloc;
use super::{app_abi, c_void, Book, Error, NonNull, Sink, Text};
use alloc::boxed::Box;
use core::{ffi::c_char, marker::PhantomData};

unsafe extern "C" {
    fn xp_content_hash(bytes: *const u8, len: usize) -> u64;
    fn xp_content_open(storage: *mut c_void, path: *const u8) -> bool;
    fn xp_content_close(storage: *mut c_void);
    fn xp_content_source(path: app_abi::Text) -> *mut c_void;
    fn xp_content_release(source: *mut c_void);
    fn xp_content_prepare(source: *mut c_void) -> *mut c_void;
    fn xp_content_size64(file: *mut c_void) -> u64;
    fn xp_content_read(file: *mut c_void, offset: u64, data: *mut u8, len: usize) -> bool;
    fn xp_content_decrypt(
        key: *const u8,
        wide: bool,
        iv: *const u8,
        input: *const u8,
        len: usize,
        out: *mut u8,
    ) -> bool;
    fn xp_content_failure(path: app_abi::Text, reason: *const c_char, missing: bool);
}

pub(super) fn hash(bytes: &[u8]) -> u64 {
    // SAFETY: SDK FNV consumes the borrowed path within this call.
    unsafe { xp_content_hash(bytes.as_ptr(), bytes.len()) }
}
pub(super) fn decrypt(
    key: &[u8; 32],
    wide: bool,
    iv: &[u8; 16],
    cipher: &[u8],
    plain: &mut [u8],
) -> bool {
    if cipher.len() != plain.len() || cipher.len() % 16 != 0 {
        return false;
    }
    // SAFETY: key and IV have fixed bounds. Equal-sized buffers are disjoint.
    unsafe {
        xp_content_decrypt(
            key.as_ptr(),
            wide,
            iv.as_ptr(),
            cipher.as_ptr(),
            cipher.len(),
            plain.as_mut_ptr(),
        )
    }
}

pub(super) struct File<'a>(NonNull<c_void>, PhantomData<&'a ()>);
impl File<'_> {
    pub fn size(&self) -> u64 {
        // SAFETY: the file owner outlives this synchronous loan.
        unsafe { xp_content_size64(self.0.as_ptr()) }
    }
    pub fn read(&self, offset: u64, bytes: &mut [u8]) -> Option<()> {
        // SAFETY: HAL writes at most the supplied length, retaining no pointer.
        unsafe { xp_content_read(self.0.as_ptr(), offset, bytes.as_mut_ptr(), bytes.len()) }
            .then_some(())
    }
}

pub(super) struct Source(NonNull<c_void>);
impl Source {
    pub fn new(path: &Text) -> Option<Self> {
        // SAFETY: native source copies the terminated path and transfers ownership.
        NonNull::new(unsafe { xp_content_source(path.wire()) }).map(Self)
    }
    pub fn prepare(&self) -> Option<File<'_>> {
        // SAFETY: the returned HalFile belongs to this source until release.
        NonNull::new(unsafe { xp_content_prepare(self.0.as_ptr()) }).map(|p| File(p, PhantomData))
    }
}
impl Drop for Source {
    fn drop(&mut self) {
        // SAFETY: unique owner, after the final file borrow.
        unsafe { xp_content_release(self.0.as_ptr()) }
    }
}

struct OpenFile(NonNull<c_void>);
impl Drop for OpenFile {
    fn drop(&mut self) {
        // SAFETY: open always constructs one HalFile, even on failure.
        unsafe { xp_content_close(self.0.as_ptr()) }
    }
}
pub(super) fn with_index<T>(
    path: &Text,
    use_index: impl FnOnce(Result<Box<Book>, Error>) -> T,
) -> T {
    let mut storage = [0usize; if size_of::<usize>() == 4 { 3 } else { 8 }];
    let raw = NonNull::from(&mut storage).cast();
    // SAFETY: C++ checks HalFile size and alignment, Text supplies the final NUL.
    let opened = unsafe { xp_content_open(raw.as_ptr(), path.wire().data) };
    let guard = OpenFile(raw);
    if !opened {
        return use_index(Err(Error::Index));
    }
    use_index(scan(&File(guard.0, PhantomData)))
}

fn scan(file: &File) -> Result<Box<Book>, Error> {
    let value = Book::scan(file)?;
    // SAFETY: the initializer writes one complete value before publication.
    let mut book = unsafe { crate::app::stable_owner::allocate(|p: *mut Book| p.write(value)) }
        .ok_or(Error::Memory)?;
    book.inspect(file)?;
    Ok(book)
}

pub(super) unsafe fn read(
    book: &Book,
    file: &File,
    path: &[u8],
    sink: Sink,
    context: *mut c_void,
) -> Result<(), Error> {
    let result = book.read(file, path, |bytes| {
        // SAFETY: the caller lends this sink/context pair for synchronous chunk delivery.
        unsafe { sink(context, bytes.as_ptr(), bytes.len()) != 0 }
    });
    if let Err(error) = result {
        let missing = matches!(error, Error::Missing)
            && super::probe_heap(path.len().saturating_add(48)).is_some();
        // SAFETY: log uses a length-bounded path and a static terminated diagnostic.
        unsafe {
            xp_content_failure(
                app_abi::Text::from_bytes(path),
                error.message().as_ptr(),
                missing,
            )
        }
    }
    result
}

// Epub.cpp still owns a native virtual decryptor. Its unique_ptr owns this Box.
#[no_mangle]
unsafe extern "C" fn xp_content_scan(
    file: NonNull<c_void>,
    reason: &mut *const c_char,
) -> *mut Book {
    match scan(&File(file, PhantomData)) {
        Ok(book) => Box::into_raw(book),
        Err(e) => {
            *reason = e.message().as_ptr();
            core::ptr::null_mut()
        }
    }
}
#[no_mangle]
unsafe extern "C" fn xp_content_install(book: &mut Book, key: *const u8, length: usize) {
    // SAFETY: the adapter lends only the initialized key bytes.
    if matches!(length, 16 | 32) {
        book.install(unsafe { core::slice::from_raw_parts(key, length) })
    }
}
#[no_mangle]
unsafe extern "C" fn xp_content_drop(book: *mut Book) {
    // SAFETY: one consuming release per successful scan.
    unsafe { drop(Box::from_raw(book)) }
}
#[no_mangle]
unsafe extern "C" fn xp_content_encrypted(book: &Book, path: app_abi::Text) -> bool {
    // SAFETY: path borrows the caller's string during this call.
    unsafe { path.bytes() }.is_some_and(|p| book.encrypted(p))
}
#[no_mangle]
unsafe extern "C" fn xp_content_size(book: &Book, path: app_abi::Text) -> u32 {
    // SAFETY: path borrows the caller's string during this call.
    unsafe { path.bytes() }.map_or(0, |p| book.size(p))
}
#[no_mangle]
unsafe extern "C" fn xp_content_stream(
    book: &Book,
    file: NonNull<c_void>,
    path: app_abi::Text,
    sink: Sink,
    context: *mut c_void,
) -> bool {
    // SAFETY: the virtual adapter lends its file, path and sink until return.
    unsafe {
        path.bytes()
            .is_some_and(|p| read(book, &File(file, PhantomData), p, sink, context).is_ok())
    }
}
