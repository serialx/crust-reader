//! Metadata cache reads and cumulative-size windows over borrowed owners.
#[cfg(not(crust_shipping))]
use crate::book_limits::METADATA_WINDOW;
use core::ffi::c_void;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Services {
    ctx: *mut c_void,
    operation: Option<unsafe extern "C" fn(*mut c_void, u32, u32) -> u32>,
    read: unsafe extern "C" fn(*mut c_void, u32, *mut u8, usize) -> usize,
    field: unsafe extern "C" fn(*mut c_void, u32, usize) -> *mut u8,
    diagnostic: Option<unsafe extern "C" fn(*mut c_void, u32, u32)>,
}
#[repr(u32)]
#[derive(Clone, Copy)]
pub(crate) enum Op {
    #[cfg(not(crust_shipping))]
    ResetWriter = 0,
    #[cfg(not(crust_shipping))]
    Open = 1,
    Size = 2,
    Position = 4,
    #[cfg(not(crust_shipping))]
    Close = 3,
    #[cfg(not(crust_shipping))]
    ResetWindow = 8,
    #[cfg(not(crust_shipping))]
    ReserveWindow = 9,
    Seek = 10,
    #[cfg(not(crust_shipping))]
    AddWindowStart = 12,
    #[cfg(not(crust_shipping))]
    WindowStart = 20,
    #[cfg(not(crust_shipping))]
    WindowCount = 22,
    #[cfg(not(crust_shipping))]
    Lock = 23,
    #[cfg(not(crust_shipping))]
    FillFile = 24,
    #[cfg(not(crust_shipping))]
    FillSeek = 25,
    #[cfg(not(crust_shipping))]
    FillPosition = 29,
    #[cfg(not(crust_shipping))]
    PrepareTemporary = 35,
    #[cfg(not(crust_shipping))]
    TemporaryExists = 36,
    #[cfg(not(crust_shipping))]
    TemporaryRemove = 37,
    #[cfg(not(crust_shipping))]
    DropTemporary = 38,
    #[cfg(not(crust_shipping))]
    SpineRecord = 39,
}

#[cfg(not(crust_shipping))]
#[repr(u32)]
#[derive(Clone, Copy)]
enum Field {
    Lut,
    SpineCount,
    TocCount,
    Title,
    Author,
    Language,
    Cover,
    Text,
    Href,
    Cumulative,
    TocIndex,
    TocTitle,
    TocHref,
    TocAnchor,
    Level,
    SpineIndex,
    BookSize,
    Loaded,
    WindowFirst,
    Window,
}
#[cfg(not(crust_shipping))]
impl Field {
    fn width(self) -> usize {
        match self {
            Self::SpineCount | Self::TocCount | Self::TocIndex | Self::SpineIndex => 2,
            Self::Loaded | Self::Level => 1,
            _ => 4,
        }
    }
}
#[cfg(not(crust_shipping))]
impl Services {
    fn window(&self, index: u32) -> u32 {
        unsafe {
            u32::from_le(core::ptr::read_unaligned(
                (self.field)(self.ctx, Field::Window as u32 + index, 0).cast(),
            ))
        }
    }
    fn scalar(&self, field: Field) -> u32 {
        let mut bytes = [0; 4];
        unsafe {
            core::ptr::copy_nonoverlapping(
                (self.field)(self.ctx, field as u32, 0),
                bytes.as_mut_ptr(),
                field.width(),
            );
        }
        u32::from_le_bytes(bytes)
    }
    fn set(&self, field: Field, value: u32) {
        unsafe {
            core::ptr::copy_nonoverlapping(
                value.to_le_bytes().as_ptr(),
                (self.field)(self.ctx, field as u32, 0),
                field.width(),
            );
        }
    }
}
impl Services {
    fn call(&self, op: Op, arg: u32) -> u32 {
        self.operation
            .map_or(0, |call| unsafe { call(self.ctx, op as u32, arg) })
    }
    fn get(&self, op: Op) -> u32 {
        self.call(op, 0)
    }
    #[cfg(not(crust_shipping))]
    fn log(&self, event: u32, arg: u32) {
        if let Some(log) = self.diagnostic {
            unsafe { log(self.ctx, event, arg) };
        }
    }
}
impl Services {
    fn read(&self, file: u32, bytes: &mut [u8]) -> bool {
        unsafe { (self.read)(self.ctx, file, bytes.as_mut_ptr(), bytes.len()) == bytes.len() }
    }
    #[cfg(not(crust_shipping))]
    fn pod(&self, file: u32, field: u32, width: usize) -> bool {
        // Native POD destinations are initialized and little endian on supported targets.
        unsafe { (self.read)(self.ctx, file, (self.field)(self.ctx, field, width), width) == width }
    }
    fn length(&self, end: u32) -> Option<u32> {
        let mut bytes = [0; 4];
        if !self.read(0, &mut bytes) {
            return None;
        }
        let length = u32::from_le_bytes(bytes);
        (length <= end.checked_sub(self.get(Op::Position))?).then_some(length)
    }
    #[cfg(not(crust_shipping))]
    fn string(&self, field: Field, end: u32) -> bool {
        let Some(length) = self.length(end) else {
            return false;
        };
        let len = length as usize;
        unsafe { (self.read)(self.ctx, 0, (self.field)(self.ctx, field as u32, len), len) == len }
    }
    fn skip_string(&self, end: u32) -> bool {
        let Some(length) = self.length(end) else {
            return false;
        };
        self.call(Op::Seek, self.get(Op::Position) + length) != 0
    }
    #[cfg(not(crust_shipping))]
    fn spine(&self, end: u32) -> bool {
        self.call(Op::SpineRecord, 1);
        self.string(Field::Href, end)
            && self.pod(0, Field::Cumulative as u32, 4)
            && self.pod(0, Field::TocIndex as u32, 2)
    }
}
#[cfg(not(crust_shipping))]
fn fill(s: &Services, first: u32) -> bool {
    use Op::*;
    s.set(Field::WindowFirst, u32::MAX);
    let mut position = [0; 4];
    let mut ok = s.call(FillFile, 1) != 0
        && s.call(
            FillSeek,
            s.scalar(Field::Lut).wrapping_add(first.wrapping_mul(4)),
        ) != 0
        && s.read(1, &mut position)
        && s.call(FillSeek, u32::from_le_bytes(position)) != 0;
    let mut i = 0;
    while ok && i < METADATA_WINDOW && first + i < s.scalar(Field::SpineCount) {
        let mut length = [0; 4];
        ok = s.read(1, &mut length)
            && s.call(
                FillSeek,
                s.get(FillPosition).wrapping_add(u32::from_le_bytes(length)),
            ) != 0
            && s.pod(1, Field::Window as u32 + i, 4)
            && s.call(FillSeek, s.get(FillPosition).wrapping_add(2)) != 0;
        i += 1;
    }
    if ok {
        s.set(Field::WindowFirst, first);
    }
    s.call(FillFile, 0);
    ok
}
#[cfg(not(crust_shipping))]
fn load_records(s: &Services) -> bool {
    use Op::*;
    if !s.pod(0, Field::Lut as u32, 4)
        || !s.pod(0, Field::SpineCount as u32, 2)
        || !s.pod(0, Field::TocCount as u32, 2)
    {
        return false;
    }
    let size = s.get(Size);
    let lut = s.scalar(Field::Lut);
    let spine = s.scalar(Field::SpineCount);
    let toc = s.scalar(Field::TocCount);
    let Some(records) = lut.checked_add((spine + toc) * 4) else {
        return false;
    };
    if records > size {
        return false;
    }
    for field in [
        Field::Title,
        Field::Author,
        Field::Language,
        Field::Cover,
        Field::Text,
    ] {
        if !s.string(field, lut) {
            return false;
        }
    }
    if s.get(Position) != lut || s.call(Seek, records) == 0 {
        return false;
    }
    s.get(ResetWindow);
    s.set(Field::BookSize, 0);
    s.set(Field::WindowFirst, u32::MAX);
    s.call(ReserveWindow, spine.div_ceil(METADATA_WINDOW));
    for i in 0..spine {
        if i % METADATA_WINDOW == 0 {
            s.call(AddWindowStart, s.scalar(Field::BookSize));
        }
        if !s.skip_string(size) || !s.pod(0, Field::BookSize as u32, 4) || !s.read(0, &mut [0; 2]) {
            return false;
        }
    }
    if toc == 0 {
        return s.get(Position) == size;
    }
    // Check the tail without decoding every TOC title on a warm open.
    let first = s.get(Position);
    let mut last = [0; 4];
    if s.call(Seek, records - 4) == 0 || !s.read(0, &mut last) {
        return false;
    }
    let offset = u32::from_le_bytes(last);
    offset >= first
        && offset < size
        && s.call(Seek, offset) != 0
        && s.skip_string(size)
        && s.skip_string(size)
        && s.skip_string(size)
        && s.read(0, &mut [0; 3])
        && s.get(Position) == size
}

/// # Safety
/// Services exclusively own the metadata object until this call returns.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_metadata_load(services: *const Services) -> u8 {
    use Op::*;
    let Some(s) = services.as_ref().copied().filter(|s| s.operation.is_some()) else {
        return 0;
    };
    s.set(Field::Loaded, 0);
    s.get(ResetWriter);
    if s.get(Open) == 0 {
        return 0;
    }
    let mut version = [0];
    s.read(0, &mut version);
    let version = u32::from(version[0]);
    if version != 11 {
        s.log(0, version);
        s.get(Close);
        return 0;
    }
    if !load_records(&s) {
        s.get(Close);
        return 0;
    }
    s.set(Field::Loaded, 1);
    s.log(1, 0);
    1
}
/// # Safety
/// Services are borrowed; Lock establishes the existing window mutex until context destruction.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_metadata_cumulative(services: *const Services, index: i32) -> u32 {
    use Op::*;
    let Some(s) = services.as_ref().copied().filter(|s| s.operation.is_some()) else {
        return 0;
    };
    if s.scalar(Field::Loaded) == 0 || index < 0 || index as u32 >= s.scalar(Field::SpineCount) {
        return 0;
    }
    let index = index as u32;
    if index == s.scalar(Field::SpineCount) - 1 {
        return s.scalar(Field::BookSize);
    }
    let first = index / METADATA_WINDOW * METADATA_WINDOW;
    if index - first == METADATA_WINDOW - 1 {
        return s.call(WindowStart, index / METADATA_WINDOW + 1);
    }
    s.get(Lock);
    if s.scalar(Field::WindowFirst) != first && !fill(&s, first) {
        return s.call(WindowStart, index / METADATA_WINDOW);
    }
    s.window(index - first)
}
/// # Safety
/// Services and window storage remain valid; Lock establishes the existing window mutex.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_metadata_spine(services: *const Services, size: u32) -> i32 {
    use Op::*;
    let Some(s) = services.as_ref().copied().filter(|s| s.operation.is_some()) else {
        return -1;
    };
    if s.scalar(Field::Loaded) == 0
        || s.scalar(Field::SpineCount) == 0
        || size > s.scalar(Field::BookSize)
    {
        return -1;
    }
    let mut low = 1;
    let mut count = s.get(WindowCount) - 1;
    while count > 0 {
        let step = count / 2;
        let middle = low + step;
        if s.call(WindowStart, middle) < size {
            low = middle + 1;
            count -= step + 1;
        } else {
            count = step;
        }
    }
    let first = (low - 1) * METADATA_WINDOW;
    let last = s.scalar(Field::SpineCount).min(first + METADATA_WINDOW) - 1;
    s.get(Lock);
    if s.scalar(Field::WindowFirst) != first && !fill(&s, first) {
        return last as i32;
    }
    for i in first..last {
        if s.window(i - first) >= size {
            return i as i32;
        }
    }
    last as i32
}

/// # Safety
/// Services exclusively borrow the cache's shared read cursor until return.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_metadata_entry(
    services: *const Services,
    index: i32,
    toc: u8,
) -> u8 {
    let Some(s) = services.as_ref().copied().filter(|s| s.operation.is_some()) else {
        return 0;
    };
    let toc = toc != 0;
    if s.scalar(Field::Loaded) == 0 {
        s.log(if toc { 4 } else { 2 }, 0);
        return 0;
    }
    if index < 0
        || index as u32
            >= s.scalar(if toc {
                Field::TocCount
            } else {
                Field::SpineCount
            })
    {
        s.log(if toc { 5 } else { 3 }, index as u32);
        return 0;
    }
    let base = if toc { s.scalar(Field::SpineCount) } else { 0 };
    let mut position = [0; 4];
    let size = s.get(Op::Size);
    if s.call(Op::Seek, s.scalar(Field::Lut) + (base + index as u32) * 4) == 0
        || !s.read(0, &mut position)
        || u32::from_le_bytes(position) >= size
        || s.call(Op::Seek, u32::from_le_bytes(position)) == 0
    {
        return 0;
    }
    if !toc {
        return s.spine(size) as u8;
    }
    for field in [Field::TocTitle, Field::TocHref, Field::TocAnchor] {
        if !s.string(field, size) {
            return 0;
        }
    }
    (s.pod(0, Field::Level as u32, 1) && s.pod(0, Field::SpineIndex as u32, 2)) as u8
}
/// # Safety
/// Services and temporary path storage remain exclusively borrowed until return.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_metadata_cleanup(services: *const Services) -> u8 {
    let Some(s) = services.as_ref().copied().filter(|s| s.operation.is_some()) else {
        return 0;
    };
    for id in 0..2 {
        s.call(Op::PrepareTemporary, id);
        if s.get(Op::TemporaryExists) != 0 {
            s.get(Op::TemporaryRemove);
        }
        s.get(Op::DropTemporary);
    }
    1
}

fn progress_sizes(s: &Services, spine: u32) -> Option<[u32; 4]> {
    let size = s.get(Op::Size);
    let mut header = [0; 9];
    if !s.read(0, &mut header) || header[0] != 11 {
        return None;
    }
    let lut = u32::from_le_bytes(header[1..5].try_into().ok()?);
    let count = u32::from(u16::from_le_bytes([header[5], header[6]]));
    let entries = count + u32::from(u16::from_le_bytes([header[7], header[8]]));
    let start = lut.checked_add(entries * 4)?;
    if count == 0 || spine > count || start > size {
        return None;
    }
    for _ in 0..5 {
        if !s.skip_string(lut) {
            return None;
        }
    }
    if s.get(Op::Position) != lut {
        return None;
    }
    let word = |pos| {
        let mut bytes = [0; 4];
        (s.call(Op::Seek, pos) != 0 && s.read(0, &mut bytes)).then(|| u32::from_le_bytes(bytes))
    };
    let cumulative = |index: u32| {
        let slot = lut + index * 4;
        let pos = word(slot)?;
        if pos < start || (index == 0 && pos != start) {
            return None;
        }
        // Each spine stores an href length, href bytes, cumulative size and TOC index.
        let end = pos.checked_add(10)?.checked_add(word(pos)?)?;
        let next = if index + 1 < entries {
            word(slot + 4)?
        } else {
            size
        };
        if end != next || end > size {
            return None;
        }
        word(end - 6)
    };
    let first = cumulative(0)?;
    let total = cumulative(count - 1)?;
    if total == 0 || first > total {
        return None;
    }
    if spine == count {
        return Some([total, total, total, first]);
    }
    let before = if spine == 0 {
        0
    } else {
        cumulative(spine - 1)?
    };
    let through = cumulative(spine)?;
    (before <= through && through <= total && (spine == 0 || first <= before))
        .then_some([before, through, total, first])
}

/// # Safety
/// The caller lends an open book.bin and four writable output words for this call.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_metadata_progress(
    services: *const Services,
    spine: u16,
    output: *mut [u32; 4],
) -> u8 {
    let Some(s) = services.as_ref() else { return 0 };
    let Some(sizes) = progress_sizes(s, spine.into()) else {
        return 0;
    };
    output.write(sizes);
    1
}

// Progress reads use only the source cursor, with no destination fields or diagnostics.
/// # Safety
/// The callbacks must operate on one borrowed cursor for the duration of the query.
pub(crate) unsafe fn home_sizes(
    ctx: *mut c_void,
    operation: unsafe extern "C" fn(*mut c_void, u32, u32) -> u32,
    read: unsafe extern "C" fn(*mut c_void, u32, *mut u8, usize) -> usize,
    spine: u16,
) -> Option<[u32; 4]> {
    unsafe extern "C" fn unused(_: *mut c_void, _: u32, _: usize) -> *mut u8 {
        core::ptr::null_mut()
    }
    progress_sizes(
        &Services {
            ctx,
            operation: Some(operation),
            read,
            field: unused,
            diagnostic: None,
        },
        spine.into(),
    )
}
