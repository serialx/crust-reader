#![allow(unsafe_code)]
//! XTC file lifetime, lazy metadata and page reads over a borrowed file.
use crate::xtc::{self, ChapterAction, Entry, Header, OK, READ_ERROR};
use core::{cell::Cell, ffi::c_void};

// Stable chapter storage shared by the book owner and its read-only menu loan.
#[repr(C)]
pub struct XpXtcChapterRow {
    pub name: *const u8,
    pub name_len: usize,
    pub inline_name: [u8; 16],
    pub start_page: u16,
    pub end_page: u16,
}

const FILE_NOT_FOUND: i32 = 1;
const PAGE_OUT_OF_RANGE: i32 = 5;
pub const MEMORY_ERROR: i32 = 8;

#[repr(u32)]
pub enum Diagnostic {
    HeaderMagic = 1,
    HeaderVersion = 2,
    Header = 3,
    Title = 4,
    Author = 5,
    TableZero = 6,
    TableBounds = 7,
    TableSeek = 8,
    FirstEntry = 9,
    TableValidated = 10,
    HeaderRead = 11,
    TitleRead = 12,
    AuthorRead = 13,
    FirstPageRead = 14,
    Opened = 15,
    Reopen = 16,
    EntrySeek = 17,
    EntryRead = 18,
    Chapters = 19,
    LazyChapters = 20,
    PageSeek = 21,
    PageHeader = 22,
    PageMagic = 23,
    PagePayload = 24,
    BufferSmall = 25,
    PageRead = 26,
    PageDepth = 27,
}

#[repr(C)]
pub struct State {
    pub header: Cell<Header>,
    pub width: Cell<u16>,
    pub height: Cell<u16>,
    pub depth: Cell<u8>,
    pub opened: Cell<bool>,
    pub has_chapters: Cell<bool>,
    pub chapters_loaded: Cell<bool>,
    pub error: Cell<i32>,
}
pub enum FileCommand {
    Open,
    IsOpen,
    Close,
    Seek(u64),
}

pub enum Metadata<'a> {
    Clear,
    Title(&'a [u8]),
    Author(&'a [u8]),
    Shrink,
    ClearChapters,
    ReserveChapters(usize),
    Chapter {
        name: &'a [u8],
        start: u16,
        end: u16,
    },
}

// A read may target uninitialized page storage. Never form an initialized
// slice over it or change the pointer for a zero-length read.
pub struct Destination<'a> {
    data: *mut u8,
    len: usize,
    borrow: core::marker::PhantomData<&'a mut [core::mem::MaybeUninit<u8>]>,
}

impl<'a> Destination<'a> {
    pub fn spare(bytes: &'a mut [core::mem::MaybeUninit<u8>]) -> Self {
        Self {
            data: bytes.as_mut_ptr().cast(),
            len: bytes.len(),
            borrow: core::marker::PhantomData,
        }
    }

    pub fn into_parts(self) -> (*mut u8, usize) {
        (self.data, self.len)
    }
}

pub trait Services {
    /// Close has no failure result. The other commands return the HAL answer.
    fn file(&self, command: FileCommand) -> bool;
    fn size(&self) -> u64;
    fn read_into(&self, out: Destination<'_>) -> i32;
    /// The chapter count after the operation. Only an append consumes it.
    fn update(&self, change: Metadata<'_>) -> usize;
    fn log(&self, event: Diagnostic, a: u32, b: u32, c: u32);

    fn read(&self, out: &mut [u8]) -> usize {
        let count = self.read_into(Destination {
            data: out.as_mut_ptr(),
            len: out.len(),
            borrow: core::marker::PhantomData,
        });
        if count < 0 {
            usize::MAX
        } else {
            count as usize
        }
    }
    fn seek(&self, offset: u64) -> bool {
        self.file(FileCommand::Seek(offset))
    }
    fn ensure_open(&self) -> bool {
        self.file(FileCommand::IsOpen) || self.file(FileCommand::Open)
    }
    fn close_if_open(&self) {
        if self.file(FileCommand::IsOpen) {
            self.file(FileCommand::Close);
        }
    }
}

pub fn close(state: &State, io: &impl Services) {
    io.close_if_open();
    state.opened.set(false);
    state.chapters_loaded.set(false);
    io.update(Metadata::ClearChapters);
    io.update(Metadata::Clear);
    state.has_chapters.set(false);
    state.header.set(Header::default());
}

// The partial prefix is visible on a failed read. Preserve the unread tail
// of the caller's header, including on a failed second open.
unsafe fn header(state: &State, io: &impl Services) -> i32 {
    let mut bytes = [0u8; 56];
    let count = io.read(&mut bytes);
    if count <= bytes.len() {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), state.header.as_ptr().cast(), count);
    }
    if count == bytes.len() {
        let depth = xtc::bit_depth(&bytes);
        if depth != 0 {
            state.depth.set(depth);
        }
    }
    let error = if count != bytes.len() {
        READ_ERROR
    } else {
        match xtc::header(&bytes) {
            Ok(header) => {
                state.header.set(header);
                OK
            }
            Err(error) => error,
        }
    };
    match error {
        xtc::INVALID_MAGIC => io.log(Diagnostic::HeaderMagic, 0, 0, 0),
        xtc::INVALID_VERSION => io.log(Diagnostic::HeaderVersion, 0, 0, 0),
        OK => io.log(Diagnostic::Header, 0, 0, 0),
        _ => {}
    }
    error
}
fn metadata(io: &impl Services, author: bool) -> i32 {
    if !io.seek(u64::from(xtc::metadata_offset(author))) {
        return READ_ERROR;
    }
    let mut bytes = [0u8; 128];
    let length = if author { 63 } else { 127 };
    io.read(&mut bytes[..length]);
    let size = xtc::text_len(&bytes[..length]);
    io.update(if author {
        Metadata::Author(&bytes[..size])
    } else {
        Metadata::Title(&bytes[..size])
    });
    io.log(
        if author {
            Diagnostic::Author
        } else {
            Diagnostic::Title
        },
        0,
        0,
        0,
    );
    OK
}
fn first_page(state: &State, io: &impl Services) -> i32 {
    let file_size = io.size();
    if !xtc::table_valid(&state.header.get(), file_size) {
        io.log(
            if state.header.get().page_table_offset == 0 {
                Diagnostic::TableZero
            } else {
                Diagnostic::TableBounds
            },
            file_size as u32,
            (file_size >> 32) as u32,
            0,
        );
        return xtc::CORRUPTED_HEADER;
    }
    if !io.seek(state.header.get().page_table_offset) {
        io.log(Diagnostic::TableSeek, 0, 0, 0);
        return READ_ERROR;
    }
    let mut bytes = [0u8; 16];
    if io.read(&mut bytes) != bytes.len() {
        io.log(Diagnostic::FirstEntry, 0, 0, 0);
        return READ_ERROR;
    }
    let Ok(entry) = xtc::entry(&bytes) else {
        return READ_ERROR;
    };
    state.width.set(entry.width);
    state.height.set(entry.height);
    io.log(Diagnostic::TableValidated, 0, 0, 0);
    // Some converters wrap XTH pages in XTC containers or vice versa.
    let mut magic = [0; 4];
    if entry.offset <= file_size.saturating_sub(4)
        && io.seek(entry.offset)
        && io.read(&mut magic) == 4
    {
        let depth = match &magic {
            b"XTH\0" => 2,
            b"XTG\0" => 1,
            _ => return OK,
        };
        if depth != state.depth.get() {
            io.log(
                Diagnostic::PageDepth,
                state.depth.get().into(),
                depth.into(),
                0,
            );
            state.depth.set(depth);
        }
    }
    OK
}

/// # Safety
/// The previous session must be closed and the new path assigned. No old
/// view of the header may be used while a partial read overwrites its prefix.
pub unsafe fn open(state: &State, io: &impl Services) -> i32 {
    if !io.file(FileCommand::Open) {
        state.error.set(FILE_NOT_FOUND);
        return state.error.get();
    }
    state.error.set(header(state, io));
    if state.error.get() != OK {
        io.log(Diagnostic::HeaderRead, state.error.get() as u32, 0, 0);
        io.file(FileCommand::Close);
        return state.error.get();
    }
    if state.header.get().has_metadata != 0 {
        state.error.set(metadata(io, false));
        if state.error.get() != OK {
            io.log(Diagnostic::TitleRead, state.error.get() as u32, 0, 0);
            io.file(FileCommand::Close);
            return state.error.get();
        }
        state.error.set(metadata(io, true));
        if state.error.get() != OK {
            io.log(Diagnostic::AuthorRead, state.error.get() as u32, 0, 0);
            io.file(FileCommand::Close);
            return state.error.get();
        }
        io.update(Metadata::Shrink);
    }
    state.error.set(first_page(state, io));
    if state.error.get() != OK {
        io.log(Diagnostic::FirstPageRead, state.error.get() as u32, 0, 0);
        io.file(FileCommand::Close);
        return state.error.get();
    }
    state
        .has_chapters
        .set(xtc::has_chapters(&state.header.get()));
    state.chapters_loaded.set(false);
    io.file(FileCommand::Close);
    state.opened.set(true);
    io.log(Diagnostic::Opened, 0, 0, 0);
    OK
}

pub fn page_info(state: &State, io: &impl Services, index: u32, out: &mut Entry) -> bool {
    if index >= u32::from(state.header.get().page_count) {
        return false;
    }
    if !io.ensure_open() {
        io.log(Diagnostic::Reopen, 0, 0, 0);
        return false;
    }
    let offset = state
        .header
        .get()
        .page_table_offset
        .wrapping_add(u64::from(index) * 16);
    if !io.seek(offset) {
        io.log(
            Diagnostic::EntrySeek,
            index,
            offset as u32,
            (offset >> 32) as u32,
        );
        return false;
    }
    let mut bytes = [0u8; 16];
    if io.read(&mut bytes) != bytes.len() {
        io.log(Diagnostic::EntryRead, index, 0, 0);
        return false;
    }
    let Ok(entry) = xtc::entry(&bytes) else {
        return false;
    };
    *out = entry;
    true
}

fn read_chapters(state: &State, io: &impl Services) -> i32 {
    io.update(Metadata::ClearChapters);
    if !io.ensure_open() {
        return READ_ERROR;
    }
    let mut flag = [0u8; 1];
    if !io.seek(0x0b) || io.read(&mut flag) != 1 {
        return READ_ERROR;
    }
    if !xtc::chapter_flag(flag[0]) {
        return OK;
    }
    let mut bytes = [0u8; 96];
    if !io.seek(0x30) || io.read(&mut bytes[..8]) != 8 {
        return READ_ERROR;
    }
    let (offset, count) = xtc::chapter_span(&state.header.get(), &bytes[..8], io.size());
    let count = count as usize;
    if count == 0 {
        return OK;
    }
    if !io.seek(offset) {
        return READ_ERROR;
    }
    io.update(Metadata::ReserveChapters(count));
    let mut emitted = 0;
    for _ in 0..count {
        if io.read(&mut bytes) != bytes.len() {
            return READ_ERROR;
        }
        let Ok(chapter) = xtc::chapter(&bytes, state.header.get().page_count) else {
            return READ_ERROR;
        };
        match chapter.action {
            ChapterAction::Skip => {}
            ChapterAction::Emit => {
                emitted = io.update(Metadata::Chapter {
                    name: &bytes[..usize::from(chapter.name_len)],
                    start: chapter.start,
                    end: chapter.end,
                });
            }
            ChapterAction::Stop => break,
        }
    }
    state.has_chapters.set(emitted != 0);
    io.log(Diagnostic::Chapters, emitted as u32, 0, 0);
    OK
}

pub fn chapters(state: &State, io: &impl Services) {
    if !state.chapters_loaded.get() && state.has_chapters.get() {
        let error = read_chapters(state, io);
        if error != OK {
            io.log(Diagnostic::LazyChapters, error as u32, 0, 0);
            state.has_chapters.set(false);
            io.update(Metadata::ClearChapters);
        }
        state.chapters_loaded.set(true);
        io.close_if_open();
    }
}

/// # Safety
/// Output is writable for capacity bytes and disjoint from the reader.
pub unsafe fn load(
    state: &State,
    io: &impl Services,
    index: u32,
    output: *mut u8,
    capacity: usize,
) -> usize {
    load_with(state, io, index, capacity, |size| {
        io.read_into(Destination {
            data: output,
            len: size,
            borrow: core::marker::PhantomData,
        })
    })
}

/// The destination reads
/// one validated payload from the current file position and reports its length.
pub fn load_with(
    state: &State,
    io: &impl Services,
    index: u32,
    capacity: usize,
    read_payload: impl FnOnce(usize) -> i32,
) -> usize {
    state.error.set(if !state.opened.get() {
        FILE_NOT_FOUND
    } else if index >= u32::from(state.header.get().page_count) {
        PAGE_OUT_OF_RANGE
    } else {
        OK
    });
    if state.error.get() != OK {
        return 0;
    }
    let mut entry = Entry::default();
    if !page_info(state, io, index, &mut entry) {
        state.error.set(READ_ERROR);
        return 0;
    }
    if !io.ensure_open() {
        state.error.set(FILE_NOT_FOUND);
        return 0;
    }
    if !io.seek(entry.offset) {
        io.log(
            Diagnostic::PageSeek,
            index,
            entry.offset as u32,
            (entry.offset >> 32) as u32,
        );
        state.error.set(READ_ERROR);
        return 0;
    }
    let mut bytes = [0u8; 22];
    let count = io.read(&mut bytes);
    let result = if count != bytes.len() {
        Err(READ_ERROR)
    } else {
        xtc::page(&bytes, state.depth.get(), false)
    };
    let size = match result {
        Ok(size) => size as usize,
        Err(error) => {
            state.error.set(error);
            match error {
                READ_ERROR => io.log(Diagnostic::PageHeader, index, 0, 0),
                xtc::INVALID_MAGIC => io.log(
                    Diagnostic::PageMagic,
                    index,
                    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
                    0,
                ),
                xtc::CORRUPTED_HEADER => io.log(
                    Diagnostic::PagePayload,
                    index,
                    u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]),
                    xtc::bitmap_size(
                        u16::from_le_bytes([bytes[4], bytes[5]]),
                        u16::from_le_bytes([bytes[6], bytes[7]]),
                        state.depth.get(),
                    ),
                ),
                _ => {}
            }
            return 0;
        }
    };
    if capacity < size {
        io.log(Diagnostic::BufferSmall, size as u32, capacity as u32, 0);
        state.error.set(MEMORY_ERROR);
        return 0;
    }
    let count = read_payload(size);
    if count < 0 || count as usize != size {
        io.log(Diagnostic::PageRead, size as u32, count as u32, 0);
        state.error.set(READ_ERROR);
        return 0;
    }
    state.error.set(OK);
    count as usize
}

#[repr(C)]
pub struct Stream {
    pub context: *mut c_void,
    pub allocate: unsafe extern "C" fn(*mut c_void, usize) -> *mut u8,
    pub emit: unsafe extern "C" fn(*mut c_void, *const u8, usize, usize),
}
/// # Safety
/// Stream allocates initialized chunk storage, retains
/// its ownership until return, and borrows each emitted span only for the callback.
pub unsafe fn stream(
    state: &State,
    io: &impl Services,
    index: u32,
    chunk_size: usize,
    sink: &Stream,
) -> i32 {
    if !state.opened.get() {
        return FILE_NOT_FOUND;
    }
    if index >= u32::from(state.header.get().page_count) {
        return PAGE_OUT_OF_RANGE;
    }
    let mut entry = Entry::default();
    if !page_info(state, io, index, &mut entry) {
        return READ_ERROR;
    }
    if !io.ensure_open() {
        return FILE_NOT_FOUND;
    }
    if !io.seek(entry.offset) {
        return READ_ERROR;
    }
    let mut bytes = [0u8; 22];
    if io.read(&mut bytes) != bytes.len() {
        return READ_ERROR;
    }
    let size = match xtc::page(&bytes, state.depth.get(), true) {
        Ok(size) => size as usize,
        Err(error) => {
            if error == xtc::CORRUPTED_HEADER {
                io.log(
                    Diagnostic::PagePayload,
                    index,
                    u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]),
                    xtc::bitmap_size(
                        u16::from_le_bytes([bytes[4], bytes[5]]),
                        u16::from_le_bytes([bytes[6], bytes[7]]),
                        state.depth.get(),
                    ),
                );
            }
            return error;
        }
    };
    let chunk = (sink.allocate)(sink.context, chunk_size);
    if chunk.is_null() && chunk_size != 0 {
        return MEMORY_ERROR;
    }
    let mut total = 0;
    while total < size {
        let request = chunk_size.min(size - total);
        let count = io.read_into(Destination {
            data: chunk,
            len: request,
            borrow: core::marker::PhantomData,
        });
        // A negative HAL read formerly became SIZE_MAX at the consumer boundary.
        if count <= 0 || count as usize > request {
            return READ_ERROR;
        }
        (sink.emit)(sink.context, chunk, count as usize, total);
        total += count as usize;
    }
    OK
}
