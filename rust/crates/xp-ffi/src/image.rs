//! Caller-owned image contexts; all borrowed buffers live for one synchronous call.
use core::{ffi::c_void, mem, ptr, slice};
use xp_core::image::{
    self, cache::ByteSink, frame::Target, probe::Probe, Diagnostic, Pipeline, Sink,
};

#[cfg(not(target_os = "none"))]
use xp_core::image::{Config, Plan};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Callbacks {
    pub(crate) context: *mut c_void,
    pub(crate) target: unsafe extern "C" fn(*mut c_void, *mut Target),
    pub(crate) io: unsafe extern "C" fn(*mut c_void, u32, *const u8, usize) -> bool,
    pub(crate) diagnostic: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u32, u32, u32)>,
}
impl ByteSink for Callbacks {
    fn image_diagnostic(&mut self, event: Diagnostic, a: u32, b: u32, c: u32, d: u32) {
        if let Some(callback) = self.diagnostic {
            unsafe { callback(self.context, event as u32, a, b, c, d) };
        }
    }
    fn open(&mut self) -> bool {
        unsafe { (self.io)(self.context, 0, ptr::null(), 0) }
    }
    fn write(&mut self, bytes: &[u8]) -> bool {
        unsafe { (self.io)(self.context, 1, bytes.as_ptr(), bytes.len()) }
    }
    fn close(&mut self) -> bool {
        unsafe { (self.io)(self.context, 2, ptr::null(), 0) }
    }
    fn abort(&mut self) {
        unsafe {
            (self.io)(self.context, 3, ptr::null(), 0);
        }
    }
}
// SAFETY: xp_image_init requires the C target callback to lend exclusive valid memory.
unsafe impl Sink for Callbacks {
    fn target(&mut self) -> Target {
        let mut target = Target {
            data: ptr::null_mut(),
            len: 0,
            stride: 0,
            origin: 0,
            rows: 0,
            width: 0,
            height: 0,
            mode: 0,
            orientation: 0,
            absolute: 0,
        };
        unsafe {
            (self.target)(self.context, &mut target);
        }
        target
    }
}
pub(crate) struct Context {
    pub(crate) pipeline: Pipeline,
    pub(crate) callbacks: Callbacks,
}
const _: () = assert!(mem::size_of::<Context>() <= 48 * mem::size_of::<usize>());
const _: () = assert!(mem::align_of::<Context>() <= mem::align_of::<usize>());
const _: () = assert!(mem::size_of::<Probe>() <= 8 * mem::size_of::<usize>());

#[repr(C)]
pub struct Row {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    stride: i32,
    pixels: *const u8,
    len: usize,
    palette: *const u8,
    palette_len: usize,
    transparent: u32,
    pixel_type: u8,
    depth: u8,
    has_alpha: u8,
}
unsafe fn bytes<'a>(data: *const u8, len: usize) -> Option<&'a [u8]> {
    if len > isize::MAX as usize || (len != 0 && data.is_null()) {
        None
    } else if len == 0 {
        Some(&[])
    } else {
        Some(slice::from_raw_parts(data, len))
    }
}
/// # Safety
/// Storage is aligned writable XpImageStorage and uninitialized. Other pointers
/// are valid, disjoint records. Callback context outlives destroy and callbacks
/// do not reenter. The target callback lends valid exclusively writable bytes.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_image_init(
    storage: *mut c_void,
    config: *const Config,
    width: i32,
    height: i32,
    progressive: bool,
    callbacks: *const Callbacks,
    plan: *mut Plan,
) -> bool {
    if storage.is_null() || config.is_null() || callbacks.is_null() || plan.is_null() {
        return false;
    }
    let mut callbacks = *callbacks;
    let Some(pipeline) = Pipeline::new(*config, width, height, progressive, &mut callbacks) else {
        return false;
    };
    *plan = pipeline.plan;
    ptr::write(
        storage.cast::<Context>(),
        Context {
            pipeline,
            callbacks,
        },
    );
    true
}
/// # Safety
/// Storage is a live exclusive initialized context, as for all context calls.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_image_prepare(storage: *mut c_void) -> bool {
    let context = &mut *storage.cast::<Context>();
    context.pipeline.prepare(&mut context.callbacks)
}
/// # Safety
/// Same live exclusive context contract as xp_image_prepare.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_image_cache_begin(storage: *mut c_void) -> bool {
    let c = &mut *storage.cast::<Context>();
    c.pipeline.start_cache(&mut c.callbacks)
}
/// # Safety
/// Row spans are readable and disjoint from context/target for this call.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_image_row(storage: *mut c_void, row: *const Row) -> bool {
    if storage.is_null() || row.is_null() {
        return false;
    }
    // SAFETY: the host reference lends a live context and readable row spans.
    unsafe { (&mut *storage.cast::<Context>()).push(&*row) }
}

impl Context {
    /// # Safety
    /// The codec lends both spans for this row only, disjoint from the target.
    pub(crate) unsafe fn push(&mut self, row: &Row) -> bool {
        // SAFETY: the spans are live for this call. bytes also checks null and length.
        let (Some(pixels), Some(palette)) = (unsafe {
            (
                bytes(row.pixels, row.len),
                bytes(row.palette, row.palette_len),
            )
        }) else {
            return false;
        };
        self.pipeline.row(
            image::Row {
                x: row.x,
                y: row.y,
                width: row.width,
                height: row.height,
                stride: row.stride,
                pixels,
                palette,
                pixel_type: row.pixel_type,
                depth: row.depth,
                has_alpha: row.has_alpha != 0,
                transparent: row.transparent,
            },
            &mut self.callbacks,
        )
    }
}
/// # Safety
/// Context is live and exclusive; success points to disjoint writable storage.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_image_finish(storage: *mut c_void, success: *mut bool) -> bool {
    let c = &mut *storage.cast::<Context>();
    let cached = c.pipeline.finish(&mut c.callbacks);
    *success = c.pipeline.success();
    cached
}
/// # Safety
/// Context is live and exclusive. Invalidates it; call exactly once after init.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_image_destroy(storage: *mut c_void) {
    let c = &mut *storage.cast::<Context>();
    c.pipeline.abort(&mut c.callbacks);
    ptr::drop_in_place(c);
}
/// # Safety
/// Storage is an aligned writable XpImageProbe object. It owns no heap memory.
#[no_mangle]
pub unsafe extern "C" fn xp_image_probe_init(storage: *mut c_void) {
    ptr::write(storage.cast::<Probe>(), Probe::default());
}
/// # Safety
/// Probe is initialized, exclusive; input borrows len readable bytes.
#[no_mangle]
pub unsafe extern "C" fn xp_image_probe_write(
    storage: *mut c_void,
    data: *const u8,
    len: usize,
) -> usize {
    let Some(data) = bytes(data, len) else {
        return 0;
    };
    (&mut *storage.cast::<Probe>()).write(data)
}
/// # Safety
/// Probe is initialized; output dimensions are valid disjoint writable integers.
#[no_mangle]
pub unsafe extern "C" fn xp_image_probe_dimensions(
    storage: *const c_void,
    width: *mut u32,
    height: *mut u32,
) -> bool {
    let Some((w, h)) = (&*storage.cast::<Probe>()).dimensions() else {
        return false;
    };
    *width = w;
    *height = h;
    true
}

/// # Safety
/// The viewer lends a valid writable band and height complete packed source rows.
#[cfg(any(feature = "display-uc8253", feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_viewer_packed_rows(
    t: &xp_core::image::frame::Target,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    pixels: *const u8,
    packing: u8,
) {
    if width <= 0 || height <= 0 || t.data.is_null() {
        return;
    }
    let stride = match packing {
        0 => (width as usize).div_ceil(4),
        1 => (width as usize).div_ceil(8),
        2 => ((width as usize).div_ceil(5) * 12).div_ceil(8),
        _ => return,
    };
    let data = core::slice::from_raw_parts(pixels, stride * height as usize);
    if x >= 0 && y >= 0 {
        let dest = core::slice::from_raw_parts_mut(t.data, t.len);
        use xp_core::image::span::{self, Packing};
        if packing < 2
            && span::paint(
                t,
                dest,
                &[data],
                x as usize,
                y as usize,
                width as usize,
                if packing == 1 {
                    Packing::Paper
                } else {
                    Packing::Levels
                },
            )
        {
            return;
        }
        if packing == 2 && paint_scaled(t, dest, x, y, width, height, data, stride) {
            return;
        }
    }
    let mut writer = xp_core::image::frame::Writer::new(*t);
    for (dy, row) in data.chunks_exact(stride).enumerate() {
        if packing == 2 {
            writer.begin_row(y + dy as i32);
            let (start, end) = writer.columns(x, width);
            for col in start..end {
                let group = col as usize / 5;
                let at = group * 3 / 2;
                let word = u16::from_le_bytes([row[at], row[at + 1]]);
                let value = (word >> ((group & 1) * 4)) & 0xfff;
                let digit = (value / [1, 5, 25, 125, 625][col as usize % 5]) % 5;
                let level = match digit {
                    0 => 3,
                    4 if t.mode == 0 => 0,
                    _ => digit as u8 - 1,
                };
                writer.pixel(x + col, level, false);
            }
        } else if packing == 1 {
            writer.begin_row(y + dy as i32);
            let (start, end) = writer.columns(x, width);
            for col in start..end {
                if row[col as usize / 8] & (0x80 >> (col & 7)) == 0 {
                    writer.pixel(x + col, 0, false);
                }
            }
        } else {
            writer.packed_row(x, y + dy as i32, width, row);
        }
    }
}

// The scalar writer handles off-panel placements and 16-bit destination-offset wrap.
#[cfg(any(feature = "display-uc8253", feature = "app-test"))]
fn visible_image(
    t: &xp_core::image::frame::Target,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> Option<(core::ops::Range<i32>, core::ops::Range<i32>)> {
    if x < 0 || y < 0 || w <= 0 || h <= 0 {
        return None;
    }
    let range =
        xp_core::image::span::band_range(t, t.len, x as usize, y as usize, w as usize, h as usize)?;
    let (first, last) = (range.start as i32, range.end as i32);
    let vertical = t.orientation & 1 == 0;
    Some(if vertical {
        ((first - x).clamp(0, w)..(last - x).clamp(0, w), 0..h)
    } else {
        (0..w, (first - y).clamp(0, h)..(last - y).clamp(0, h))
    })
}

// Three base-five digits fit in one small table. The upper two use its first two lanes.
#[cfg(any(feature = "display-uc8253", feature = "app-test"))]
const fn five_levels(black_pass: bool) -> [u8; 125] {
    let mut table = [0; 125];
    let mut n = 0;
    while n < 125 {
        let mut value = n;
        let mut i = 0;
        while i < 3 {
            let digit = value % 5;
            let level = match digit {
                0 => 3,
                4 if black_pass => 0,
                _ => digit - 1,
            };
            table[n] |= (level as u8) << (4 - 2 * i);
            value /= 5;
            i += 1;
        }
        n += 1;
    }
    table
}
#[cfg(any(feature = "display-uc8253", feature = "app-test"))]
static FIVE_LEVELS: [[u8; 125]; 2] = [five_levels(false), five_levels(true)];

// Five samples fit in 12 bits. Expand only tiles intersecting this strip.
#[cfg(any(feature = "display-uc8253", feature = "app-test"))]
fn paint_scaled(
    t: &xp_core::image::frame::Target,
    dest: &mut [u8],
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    data: &[u8],
    stride: usize,
) -> bool {
    use xp_core::image::span::{self, Packing};
    let Some((columns, lines)) = visible_image(t, x, y, w, h) else {
        return false;
    };
    if columns.is_empty() || lines.is_empty() {
        return true;
    }
    let (left, right, top, bottom) = (columns.start, columns.end, lines.start, lines.end);
    let mut tile = [0u8; 160];
    // Narrow hint bands leave space for more rows in the same tile.
    for dx in (left / 5 * 5..right).step_by(80) {
        let width = (right - dx).min(80) as usize;
        let pitch = width.div_ceil(4);
        let tile_rows = tile.len() / pitch;
        for dy in (top..bottom).step_by(tile_rows) {
            let rows = (bottom - dy).min(tile_rows as i32);
            for r in 0..rows as usize {
                let source = &data[(dy as usize + r) * stride..];
                let row = &mut tile[r * pitch..][..pitch];
                let table = &FIVE_LEVELS[(t.mode == 0) as usize];
                // Four five-sample groups produce five complete output bytes.
                let mut bits = 0u32;
                let mut pending = 0;
                let mut byte = 0;
                for c in (0..width).step_by(5) {
                    let group = (dx as usize + c) / 5;
                    let at = group * 3 / 2;
                    let word = ((u16::from_le_bytes([source[at], source[at + 1]])
                        >> ((group & 1) * 4))
                        & 4095) as usize;
                    let levels =
                        ((table[word % 125] as u32) << 4) | (table[word / 125] >> 2) as u32;
                    bits = (bits << 10) | levels;
                    pending += 10;
                    while pending >= 8 && byte < pitch {
                        pending -= 8;
                        row[byte] = (bits >> pending) as u8;
                        byte += 1;
                    }
                }
                if byte < pitch {
                    row[byte] = (bits << (8 - pending)) as u8;
                }
            }
            if !span::paint(
                t,
                dest,
                &[&tile[..rows as usize * pitch]],
                (x + dx) as usize,
                (y + dy) as usize,
                width,
                Packing::Levels,
            ) {
                return false;
            }
        }
    }
    true
}

/// # Safety
/// Each source row supplies ceil(width/4) packed bytes and ceil(width/8) coverage bytes.
/// Both arrays remain readable and disjoint from the writable target for this call.
#[cfg(any(feature = "display-uc8253", feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_sleep_overlay_rows(
    t: &xp_core::image::frame::Target,
    y: i32,
    w: i32,
    rows: i32,
    pixels: *const u8,
    coverage: *const u8,
) {
    if w <= 0 || rows <= 0 || t.data.is_null() {
        return;
    }
    if y >= 0 {
        let dest = core::slice::from_raw_parts_mut(t.data, t.len);
        let data = core::slice::from_raw_parts(pixels, (w as usize).div_ceil(4) * rows as usize);
        let mask = core::slice::from_raw_parts(coverage, (w as usize).div_ceil(8) * rows as usize);
        if paint_covered(t, dest, y, w, rows, data, mask) {
            return;
        }
    }
    let mut writer = xp_core::image::frame::Writer::new(*t);
    let stride = (w as usize).div_ceil(4);
    let mask_stride = (w as usize).div_ceil(8);
    for dy in 0..rows as usize {
        writer.begin_row(y + dy as i32);
        let (left, right) = writer.columns(0, w);
        for x in left..right {
            let i = x as usize;
            if *coverage.add(dy * mask_stride + i / 8) & (0x80 >> (i % 8)) != 0 {
                let level = (*pixels.add(dy * stride + i / 4) >> (6 - 2 * (i % 4))) & 3;
                writer.pixel(x, level, true);
            }
        }
    }
}

#[cfg(any(feature = "display-uc8253", feature = "app-test"))]
fn paint_covered(
    t: &xp_core::image::frame::Target,
    dest: &mut [u8],
    y: i32,
    w: i32,
    h: i32,
    data: &[u8],
    mask: &[u8],
) -> bool {
    use xp_core::image::frame::MODE_DITHER_BW;
    use xp_core::image::span;
    let Some((columns, lines)) = visible_image(t, 0, y, w, h) else {
        return false;
    };
    if columns.is_empty() || lines.is_empty() || t.mode > MODE_DITHER_BW {
        return true;
    }
    let (left, right, top, bottom) = (columns.start, columns.end, lines.start, lines.end);
    if t.orientation & 1 == 0 {
        span::covered_portrait(
            t,
            dest,
            y as usize,
            w as usize,
            h as usize,
            left as usize..right as usize,
            data,
            mask,
        );
        return true;
    }
    let mask_stride = (w as usize).div_ceil(8);
    let stride = (w as usize).div_ceil(4);
    if t.orientation == 1 && t.width % 8 != 0 {
        return false;
    }
    for sy in top..bottom {
        let ly = y + sy;
        let native_y = if t.orientation == 1 {
            t.height - 1 - ly
        } else {
            ly
        };
        let row = (native_y - t.origin) as usize * t.stride as usize;
        let source = &data[sy as usize * stride..][..stride];
        for (i, &covered) in mask[sy as usize * mask_stride..][..mask_stride]
            .iter()
            .enumerate()
        {
            if covered == 0 {
                continue;
            }
            let valid = 0xff << (8 - (w as usize - 8 * i).min(8));
            let nibble = |b| span::selected_nibble(b, t.mode, t.absolute != 0, 0, ly);
            let selected =
                (nibble(source[2 * i]) << 4) | nibble(source.get(2 * i + 1).copied().unwrap_or(0));
            let mask = valid & covered;
            let (mask, bits) = match t.mode {
                0 | MODE_DITHER_BW => (mask, !selected),
                _ if t.absolute != 0 => (mask, selected),
                _ => (mask & selected, selected),
            };
            let (col, mask, bits) = if t.orientation == 1 {
                (
                    t.width as usize / 8 - 1 - i,
                    mask.reverse_bits(),
                    bits.reverse_bits(),
                )
            } else {
                (i, mask, bits)
            };
            let byte = &mut dest[row + col];
            *byte = (*byte & !mask) | (bits & mask);
        }
    }
    true
}
