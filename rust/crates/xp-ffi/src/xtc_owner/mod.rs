//! XTC format resources in stable caller storage, over the existing HAL reader.
pub mod abi;
mod chapters;
#[cfg(feature = "display-uc8253")]
pub(crate) mod resident;
mod text;

use abi::*;
use chapters::Chapters;
use core::{
    cell::{Cell, UnsafeCell},
    ffi::c_void,
    mem::size_of,
    ptr,
};
use text::Text;
use xp_core::{
    book_io::xtc_reader::{self, Destination, Diagnostic, FileCommand, Metadata, Services, State},
    xtc::{Entry, Header},
};

#[repr(C)]
pub struct Owner {
    state: State,
    path: UnsafeCell<Text>,
    chapters: UnsafeCell<Chapters>,
    title: UnsafeCell<Text>,
    author: UnsafeCell<Text>,
    leaves: *const XpXtcLeaves,
    context: *mut c_void,
}
const _: () = {
    assert!(size_of::<Owner>() == size_of::<XpXtcOwnerStorage>());
    assert!(core::mem::align_of::<Owner>() == core::mem::align_of::<XpXtcOwnerStorage>());
    assert!(size_of::<XpXtcChapterRow>() == if size_of::<usize>() == 4 { 28 } else { 40 });
};

unsafe fn leaves(owner: *mut Owner) -> &'static XpXtcLeaves {
    &*(*owner).leaves
}
unsafe fn state<'a>(owner: *mut Owner) -> &'a State {
    &*ptr::addr_of!((*owner).state)
}
unsafe fn path(owner: *mut Owner) -> *mut Text {
    ptr::addr_of_mut!((*owner).path).cast()
}
unsafe fn title(owner: *mut Owner) -> *mut Text {
    ptr::addr_of_mut!((*owner).title).cast()
}
unsafe fn author(owner: *mut Owner) -> *mut Text {
    ptr::addr_of_mut!((*owner).author).cast()
}
unsafe fn chapters(owner: *mut Owner) -> *mut Chapters {
    ptr::addr_of_mut!((*owner).chapters).cast()
}

struct BookFile<'a> {
    owner: &'a Owner,
    leaves: &'a XpXtcLeaves,
}

/// # Safety
/// The initialized owner and its HAL context live through the operation.
/// A callback may inspect the non-lazy view but cannot start another operation.
unsafe fn services<'a>(owner: *mut Owner) -> BookFile<'a> {
    BookFile {
        // SAFETY: The operation borrows an initialized, immovable Owner.
        owner: unsafe { &*owner },
        // SAFETY: Its HAL table stays installed until the operation completes.
        leaves: unsafe { leaves(owner) },
    }
}

impl Services for BookFile<'_> {
    fn file(&self, command: FileCommand) -> bool {
        let context = self.owner.context;
        match command {
            FileCommand::Open => {
                // SAFETY: The owner keeps the path stable until the open call returns.
                let path = unsafe { (*self.owner.path.get()).data };
                // SAFETY: The initialized parser owns the context and borrows this path.
                unsafe { (self.leaves.open)(context, path) }
            }
            // SAFETY: The parser remains live even when its file is closed.
            FileCommand::IsOpen => unsafe { (self.leaves.is_open)(context) },
            FileCommand::Close => {
                // SAFETY: The parser serializes close with all file operations.
                unsafe { (self.leaves.close)(context) };
                true
            }
            // SAFETY: The parser owns the open file and checks the offset in the HAL.
            FileCommand::Seek(at) => unsafe { (self.leaves.seek)(context, at) },
        }
    }

    fn size(&self) -> u64 {
        // SAFETY: The file belongs to this live parser throughout the query.
        unsafe { (self.leaves.size)(self.owner.context) }
    }

    fn read_into(&self, out: Destination<'_>) -> i32 {
        let (data, len) = out.into_parts();
        // SAFETY: Destination lends len writable bytes for this synchronous read.
        unsafe { (self.leaves.read)(self.owner.context, data, len) }
    }

    fn update(&self, change: Metadata<'_>) -> usize {
        let title = self.owner.title.get();
        let author = self.owner.author.get();
        let chapters = self.owner.chapters.get();
        match change {
            Metadata::Clear => {
                // SAFETY: The parser has exclusive access to its initialized title.
                unsafe { Text::clear(title) };
                // SAFETY: The author is separate storage owned by this parser.
                unsafe { Text::clear(author) };
            }
            Metadata::Title(bytes) => {
                // SAFETY: The input stays live while the owner copies into its title.
                unsafe { Text::assign(title, bytes.as_ptr(), bytes.len(), self.leaves) }
            }
            Metadata::Author(bytes) => {
                // SAFETY: The author buffer is disjoint from the borrowed input.
                unsafe { Text::assign(author, bytes.as_ptr(), bytes.len(), self.leaves) }
            }
            Metadata::Shrink => {
                // SAFETY: No title view is outstanding when its storage shrinks.
                unsafe { Text::shrink(title, self.leaves) };
                // SAFETY: No author view is outstanding when its storage shrinks.
                unsafe { Text::shrink(author, self.leaves) };
            }
            Metadata::ClearChapters => {
                // SAFETY: The owner has exclusive access to its initialized chapter list.
                unsafe { Chapters::clear(chapters, self.leaves) }
            }
            Metadata::ReserveChapters(count) => {
                // SAFETY: The parser cleared the list before reserving the new rows.
                unsafe { Chapters::reserve(chapters, count, self.leaves) }
            }
            Metadata::Chapter { name, start, end } => {
                // SAFETY: The reserved row copies the name before this loan ends.
                unsafe {
                    Chapters::append(chapters, name.as_ptr(), name.len(), start, end, self.leaves)
                }
            }
        }
        // SAFETY: Updating the list leaves its header in place in the owner.
        unsafe { (*chapters).length }
    }

    fn log(&self, event: Diagnostic, a: u32, b: u32, c: u32) {
        // SAFETY: The parser context stays live throughout the scalar diagnostic.
        unsafe { (self.leaves.diagnostic)(self.owner.context, event as u32, a, b, c, 0) }
    }
}

/// # Safety
/// Storage is aligned, uninitialized and at its final address. Context and leaves
/// outlive it. Calls are serialized; callbacks may only inspect a non-lazy view.
#[no_mangle]
pub unsafe extern "C" fn xp_xtc_owner_init(
    storage: *mut XpXtcOwnerStorage,
    context: *mut c_void,
    callbacks: *const XpXtcLeaves,
) {
    let owner = storage.cast::<Owner>();
    ptr::addr_of_mut!((*owner).state).write(State {
        header: Cell::new(Header::default()),
        width: Cell::new(480),
        height: Cell::new(800),
        depth: Cell::new(1),
        opened: Cell::new(false),
        has_chapters: Cell::new(false),
        chapters_loaded: Cell::new(false),
        error: Cell::new(0),
    });
    ptr::addr_of_mut!((*owner).leaves).write(callbacks);
    ptr::addr_of_mut!((*owner).context).write(context);
    Text::init(path(owner));
    Text::init(title(owner));
    Text::init(author(owner));
    chapters(owner).write(Chapters::new());
}
/// # Safety
/// Storage contains one live initialized owner, has no outstanding loans and will
/// not be used again. The native HalFile is destroyed after this call returns.
#[no_mangle]
pub unsafe extern "C" fn xp_xtc_owner_drop(storage: *mut XpXtcOwnerStorage) {
    let owner = storage.cast::<Owner>();
    xp_xtc_owner_close(storage);
    Text::release(author(owner), leaves(owner));
    Text::release(title(owner), leaves(owner));
    Chapters::release(chapters(owner), leaves(owner));
    Text::release(path(owner), leaves(owner));
}
/// # Safety
/// Storage obeys init's contract. Path is a disjoint readable span for the call;
/// no old view/row/text loan is used after this mutation.
#[no_mangle]
pub unsafe extern "C" fn xp_xtc_owner_open(
    storage: *mut XpXtcOwnerStorage,
    bytes: *const u8,
    length: usize,
) -> i32 {
    let owner = storage.cast::<Owner>();
    let io = services(owner);
    if state(owner).opened.get() {
        xtc_reader::close(state(owner), &io);
    }
    Text::assign(path(owner), bytes, length, leaves(owner));
    xtc_reader::open(state(owner), &io)
}
/// # Safety
/// Same initialized/serialized contract as init; invalidates existing loans.
#[no_mangle]
pub unsafe extern "C" fn xp_xtc_owner_close(storage: *mut XpXtcOwnerStorage) {
    let owner = storage.cast::<Owner>();
    xtc_reader::close(state(owner), &services(owner));
}
/// # Safety
/// Same initialized/serialized contract. Output is disjoint writable storage.
/// With lazy=false only, a callback may inspect this snapshot during an operation.
/// Returned pointers are loans invalidated by close/open/drop or lazy mutation.
#[no_mangle]
pub unsafe extern "C" fn xp_xtc_owner_view(
    storage: *mut XpXtcOwnerStorage,
    lazy: bool,
    out: *mut XpXtcView,
) {
    let owner = storage.cast::<Owner>();
    if lazy {
        xtc_reader::chapters(state(owner), &services(owner));
    }
    out.write(XpXtcView {
        state: ptr::addr_of!((*owner).state),
        title: (*title(owner)).data,
        title_len: (*title(owner)).length,
        author: (*author(owner)).data,
        author_len: (*author(owner)).length,
        chapters: (*chapters(owner)).data,
        chapter_count: (*chapters(owner)).length,
    });
}
/// # Safety
/// Same contract as open; output is disjoint writable Entry storage.
#[no_mangle]
pub unsafe extern "C" fn xp_xtc_owner_page_info(
    storage: *mut XpXtcOwnerStorage,
    index: u32,
    out: *mut Entry,
) -> bool {
    let owner = storage.cast::<Owner>();
    let mut entry = Entry::default();
    if !xtc_reader::page_info(state(owner), &services(owner), index, &mut entry) {
        return false;
    }
    out.write(entry);
    true
}
/// # Safety
/// Same contract as open; output is a disjoint writable capacity-byte span.
#[no_mangle]
pub unsafe extern "C" fn xp_xtc_owner_load(
    storage: *mut XpXtcOwnerStorage,
    index: u32,
    out: *mut u8,
    capacity: usize,
) -> usize {
    let owner = storage.cast::<Owner>();
    xtc_reader::load(state(owner), &services(owner), index, out, capacity)
}
/// # Safety
/// Same contract as open. Sink and context live for the call; each emitted byte
/// span is borrowed only until emit returns. Emit may inspect a non-lazy view.
#[no_mangle]
pub unsafe extern "C" fn xp_xtc_owner_stream(
    storage: *mut XpXtcOwnerStorage,
    index: u32,
    chunk_size: usize,
    sink: *const XpXtcStream,
) -> i32 {
    struct Chunk {
        owner: *mut Owner,
        sink: *const XpXtcStream,
        bytes: *mut u8,
        length: usize,
    }
    let owner = storage.cast::<Owner>();
    let mut chunk = Chunk {
        owner,
        sink,
        bytes: ptr::null_mut(),
        length: 0,
    };
    unsafe extern "C" fn allocate(ctx: *mut c_void, n: usize) -> *mut u8 {
        let chunk = ctx.cast::<Chunk>();
        if n != 0 {
            let bytes = (leaves((*chunk).owner).allocate)(n, ALLOC_STREAM);
            bytes.write_bytes(0, n);
            (*chunk).bytes = bytes;
            (*chunk).length = n;
        }
        (*chunk).bytes
    }
    unsafe extern "C" fn emit(ctx: *mut c_void, bytes: *const u8, n: usize, offset: usize) {
        let chunk = ctx.cast::<Chunk>();
        let sink = &*(*chunk).sink;
        (sink.emit)(sink.context, bytes, n, offset);
    }
    let stream = xtc_reader::Stream {
        context: ptr::addr_of_mut!(chunk).cast(),
        allocate,
        emit,
    };
    let result = xtc_reader::stream(state(owner), &services(owner), index, chunk_size, &stream);
    if chunk.length != 0 {
        (leaves(owner).release)(chunk.bytes, chunk.length);
    }
    result
}

#[cfg(test)]
mod tests;

/// # Safety
/// Storage holds an open owner for the duration of this query.
pub(crate) unsafe fn page_count(storage: *mut XpXtcOwnerStorage) -> u32 {
    u32::from(state(storage.cast()).header.get().page_count)
}
