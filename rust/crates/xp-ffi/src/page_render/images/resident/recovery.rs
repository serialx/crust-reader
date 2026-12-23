//! Decode an illustration for an overlay without recreating the book's files.
use super::*;

struct Member<'a> {
    owner: *mut c_void,
    stream: Stream,
    href: &'a [u8],
    window: Vec<u8>,
    start: usize,
    size: usize,
    shortage: bool,
}

impl<'a> Member<'a> {
    fn open(href: &'a [u8]) -> Result<Self, LoadError> {
        let (owner, stream) = unsafe { *EXTRACTOR.0.get() };
        let stream = stream
            .filter(|_| !href.is_empty())
            .ok_or(LoadError::Unavailable)?;
        let mut window = Vec::new();
        window
            .try_reserve_exact(8192)
            .map_err(|_| LoadError::Allocation)?;
        window.resize(8192, 0);
        let mut member = Self {
            owner,
            stream,
            href,
            window,
            start: 0,
            size: 0,
            shortage: false,
        };
        member.size = member.fill(0)?;
        if member.size == 0 || member.size > i32::MAX as usize {
            return Err(LoadError::Unavailable);
        }
        Ok(member)
    }

    fn fill(&mut self, start: usize) -> Result<usize, LoadError> {
        struct Range<'a> {
            start: usize,
            position: usize,
            dest: &'a mut [u8],
        }
        unsafe extern "C" fn receive(ctx: *mut c_void, src: *const u8, len: usize) -> u8 {
            let range = &mut *ctx.cast::<Range>();
            let Some(next) = range.position.checked_add(len) else {
                return 0;
            };
            let left = range.start.max(range.position);
            let right = next.min(range.start.saturating_add(range.dest.len()));
            if right > left {
                ptr::copy_nonoverlapping(
                    src.add(left - range.position),
                    range.dest.as_mut_ptr().add(left - range.start),
                    right - left,
                );
            }
            range.position = next;
            1
        }
        let mut range = Range {
            start,
            position: 0,
            dest: &mut self.window,
        };
        let ok = unsafe {
            (self.stream)(
                self.owner,
                self.href,
                receive,
                ptr::from_mut(&mut range).cast(),
                true,
            )
        }
        .map_err(|()| LoadError::Allocation)?;
        self.start = start;
        ok.then_some(range.position).ok_or(LoadError::Unavailable)
    }

    fn read(&mut self, mut offset: usize, output: &mut [u8]) -> usize {
        let mut written = 0;
        while written < output.len() && offset < self.size {
            if !(self.start..self.start + self.window.len()).contains(&offset) {
                match self.fill(offset) {
                    Ok(size) if size == self.size => {}
                    Err(LoadError::Allocation) => {
                        self.shortage = true;
                        break;
                    }
                    _ => break,
                }
            }
            let within = offset - self.start;
            let len = (self.window.len() - within)
                .min(output.len() - written)
                .min(self.size - offset);
            output[written..written + len].copy_from_slice(&self.window[within..within + len]);
            written += len;
            offset += len;
        }
        written
    }
}

struct Output<'m, 'a> {
    member: Option<&'m mut Member<'a>>,
    image: ResidentImage,
    receipt: MonoReceipt,
    header: usize,
    rows: usize,
    // Bytes of the unfinished cache row.
    column: usize,
    closed: bool,
    shortage: bool,
}

impl Output<'_, '_> {
    // The cache writer sends its file as a byte stream. A write can hold many
    // rows and can end inside one, because it ends at a 4 KiB file offset.
    fn pack_rows(&mut self, mut bytes: &[u8]) -> bool {
        let image = &mut self.image;
        let height = (image.bottom - image.y) as usize;
        let row_bytes = image.width.div_ceil(4);
        while !bytes.is_empty() {
            if self.rows == height {
                return false;
            }
            let within = self.rows % image.rows_per_chunk;
            if within == 0 && self.column == 0 {
                let count = (height - self.rows).min(image.rows_per_chunk) * image.stride;
                let mut chunk = Vec::new();
                if chunk.try_reserve_exact(count).is_err() || image.chunks.try_reserve(1).is_err() {
                    self.shortage = true;
                    return false;
                }
                chunk.resize(count, 0);
                image.chunks.push(chunk);
            }
            let (run, rest) = bytes.split_at(bytes.len().min(row_bytes - self.column));
            let begin = within * image.stride;
            self.receipt.include(run);
            xp_core::image::span::pack_monochrome_run(
                run,
                &mut image.chunks.last_mut().unwrap()[begin..begin + image.stride],
                self.column,
                (image.x, image.y + self.rows as i32),
                image.width,
                self.receipt.dither,
            );
            self.column += run.len();
            if self.column == row_bytes {
                self.column = 0;
                self.rows += 1;
            }
            bytes = rest;
        }
        true
    }

    unsafe extern "C" fn read(raw: *mut c_void, offset: u32, dest: *mut u8, len: usize) -> usize {
        let out = &mut *raw.cast::<Self>();
        out.member
            .as_mut()
            .unwrap()
            .read(offset as usize, slice::from_raw_parts_mut(dest, len))
    }

    unsafe extern "C" fn write(raw: *mut c_void, op: u32, bytes: *const u8, len: usize) -> bool {
        let out = &mut *raw.cast::<Self>();
        let image = &mut out.image;
        let height = (image.bottom - image.y) as usize;
        match op {
            0 => out.header == 0,
            1 if out.header < 2 => {
                if len != 2 {
                    return false;
                }
                let value = u16::from_le_bytes([*bytes, *bytes.add(1)]) as usize;
                let expected = if out.header == 0 { image.width } else { height };
                out.header += 1;
                value == expected
            }
            1 => out.pack_rows(slice::from_raw_parts(bytes, len)),
            2 => {
                out.closed = out.header == 2 && out.rows == height;
                out.closed
            }
            3 => {
                out.closed = false;
                true
            }
            _ => false,
        }
    }
}

#[inline(never)]
fn decode(
    placement: &Placement<'_>,
    dither: bool,
    member: Option<&mut Member<'_>>,
    expected: Option<u32>,
) -> Result<ResidentImage, LoadError> {
    let mut target =
        unsafe { crate::page_render::gray::snapshot() }.ok_or(LoadError::Unavailable)?;
    target.glyphs.buffer = ptr::NonNull::<u8>::dangling().as_ptr();
    target.glyphs.buffer_len = 0;
    target.glyphs.rows = 0;
    let width = placement.width as usize;
    let height = placement.height as usize;
    let mut file = core::pin::pin!(File {
        storage: FileStorage {
            words: [MaybeUninit::uninit(); if size_of::<usize>() == 4 { 3 } else { 8 }]
        },
        pinned: PhantomPinned,
    });
    let mut io = Physical {
        target: Some(&target),
        image: Image {
            path: placement.path.as_ptr(),
            path_len: placement.path.len(),
            source: placement.source.as_ptr(),
            source_len: placement.source.len(),
            x: placement.x,
            y: placement.y,
            width: placement.width,
            height: placement.height,
        },
        file: file.as_mut(),
        cache: c"readback".as_ptr().cast(),
        initialized: false,
        shortage: false,
        retry_shortage: true,
        dither_images: false,
        write_cache: false,
    };
    io.scalar(FileOp::Init, 0);
    io.initialized = true;
    if member.is_none() && io.source_size().is_none_or(|len| len == 0) {
        return Err(LoadError::Unavailable);
    }
    let format = decode::format(placement.path).ok_or(LoadError::Unavailable)?;
    let stride = width.div_ceil(8);
    let mut out = Output {
        image: ResidentImage {
            monochrome: true,
            chunks: Vec::new(),
            x: placement.x,
            y: placement.y,
            width,
            stride,
            rows_per_chunk: 4096 / stride,
            bottom: placement.y + placement.height,
        },
        member,
        receipt: MonoReceipt {
            dither,
            hash: 2166136261,
        },
        header: 0,
        rows: 0,
        column: 0,
        closed: false,
        shortage: false,
    };
    out.receipt
        .dimensions(width, height as i32, width.div_ceil(4));
    let readback = decode::Readback {
        read: out.member.as_ref().map(|_| Output::read as _),
        size: out.member.as_ref().map_or(0, |m| m.size as u32),
        write: Output::write,
        context: ptr::from_mut(&mut out).cast(),
    };
    let ok = decode::render_into(&mut io, format, Some(&readback));
    if io.shortage || out.shortage || out.member.as_ref().is_some_and(|member| member.shortage) {
        return Err(LoadError::Allocation);
    }
    if !ok || !out.closed || expected.is_some_and(|hash| out.receipt.hash != hash) {
        return Err(LoadError::Unavailable);
    }
    Ok(out.image)
}

// Each step has its own frame, because a whole image decode runs below it.
#[inline(never)]
fn from_book(
    placement: &Placement<'_>,
    dither: bool,
    expected: Option<u32>,
) -> Result<ResidentImage, LoadError> {
    let mut member = Member::open(placement.source)?;
    decode(placement, dither, Some(&mut member), expected)
}

pub(super) fn recover(
    placement: &Placement<'_>,
    dither: bool,
    expected: Option<u32>,
) -> Result<ResidentImage, LoadError> {
    match decode(placement, dither, None, expected) {
        Err(LoadError::Unavailable) => from_book(placement, dither, expected),
        result => result,
    }
}
