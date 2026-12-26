#![allow(unsafe_code)]
//! SSD1677 controller policy, ported from FreeInk SDK ebbd3f59a Ssd1677Driver.
//! C3 uses controller RED RAM. Picco and buffered X4 Pro/Classic keep PSRAM history.
use crate::{constants::*, frame::Frame, ssd1677_luts::*, Bus};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Refresh {
    Full,
    Half,
    Fast,
}

// Allocations stay on the SDK heap; each returned owner must free its own block.
pub trait WindowAllocator {
    type Buffer: AsRef<[u8]> + AsMut<[u8]>;
    fn allocate(&self, size: usize) -> Option<Self::Buffer>;
}

#[derive(Debug)]
pub struct WindowAllocationFailed {
    pub bytes: usize,
}

#[derive(Clone, Copy)]
pub struct Window {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Lut {
    pub data: *const u8,
    pub len: u32,
}
impl Lut {
    const fn new(bytes: &'static [u8]) -> Self {
        assert!(bytes.len() >= 110);
        Self {
            data: bytes.as_ptr(),
            len: 110,
        }
    }
    const fn none() -> Self {
        Self {
            data: core::ptr::null(),
            len: 0,
        }
    }
    fn valid(&self) -> bool {
        if self.data.is_null() {
            self.len == 0
        } else {
            self.len == 110
        }
    }
    fn bytes(&self) -> Option<&[u8]> {
        if self.data.is_null() {
            None
        } else {
            // Initialization validates the span; its owner keeps it immutable until drop.
            Some(unsafe { core::slice::from_raw_parts(self.data, self.len as usize) })
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Config {
    pub version: u32,
    pub struct_size: u32,
    pub booster: [u8; 5],
    pub scan: u8,
    pub border_init: u8,
    pub half_temp: u8,
    pub full_seq: u8,
    pub fast_seq: u8,
    pub half_seq: u8,
    pub border_full: u8,
    pub border_fast: u8,
    pub border_half: u8,
    pub border_gray: u8,
    pub gray_power_first: u8,
    pub absolute: u8,
    pub overlay: u8,
    pub second_control: u8,
    pub restore_temp: u8,
    pub black_pulse: u8,
    pub gray: Lut,
    pub factory: Lut,
    pub fast_lut: Lut,
    pub full_lut: Lut,
    pub half_lut: Lut,
}
// Configurations borrow immutable waveform data for the controller's lifetime.
unsafe impl Sync for Config {}
impl Config {
    pub fn valid(&self) -> bool {
        self.version == 1
            && self.struct_size as usize == core::mem::size_of::<Self>()
            && [
                self.gray_power_first,
                self.absolute,
                self.overlay,
                self.second_control,
                self.restore_temp,
                self.black_pulse,
            ]
            .into_iter()
            .all(|v| v <= 1)
            && [
                self.gray,
                self.factory,
                self.fast_lut,
                self.full_lut,
                self.half_lut,
            ]
            .into_iter()
            .all(|lut| lut.valid())
            && (!self.gray.data.is_null() || (self.absolute == 0 && self.overlay == 0))
    }
}
pub fn default_config() -> &'static Config {
    &X4
}
const X4: Config = Config {
    version: 1,
    struct_size: core::mem::size_of::<Config>() as u32,
    booster: [0xae, 0xc7, 0xc3, 0xc0, 0x80],
    absolute: 1,
    overlay: 1,
    scan: 2,
    border_init: 0x80,
    half_temp: 0x5a,
    gray: Lut::new(&LUT_GRAYSCALE),
    factory: Lut::new(&LUT_FACTORY_QUALITY),
    full_seq: 0xf7,
    fast_seq: 0xfc,
    half_seq: 0xd7,
    border_full: 0xc0,
    border_fast: 0xc0,
    border_half: 0xc0,
    border_gray: 0xc0,
    gray_power_first: 0,
    second_control: 0,
    restore_temp: 0,
    black_pulse: 0,
    fast_lut: Lut::none(),
    full_lut: Lut::none(),
    half_lut: Lut::none(),
};
const STICKY: Config = Config {
    border_init: 1,
    gray: Lut::new(&LUT_GRAYSCALE_STICKY),
    fast_seq: 0xff,
    half_seq: 0,
    border_full: 1,
    border_fast: 0x80,
    border_half: 0,
    border_gray: 0x80,
    gray_power_first: 1,
    ..X4
};
static WS397: Config = Config {
    half_seq: 0xd7,
    half_temp: 0x6a,
    ..STICKY
};
static ONEPAGE: Config = Config {
    border_init: 1,
    full_seq: 0,
    half_seq: 0,
    border_full: 0,
    border_fast: 0,
    border_half: 0,
    border_gray: 0,
    ..X4
};
static METALIO: Config = Config {
    border_init: 1,
    half_temp: 0x6a,
    gray: Lut::new(&LUT_GRAYSCALE_METALIO),
    factory: Lut::new(&LUT_FACTORY_QUALITY_METALIO),
    border_full: 1,
    border_fast: 0x80,
    border_half: 1,
    second_control: 1,
    restore_temp: 1,
    black_pulse: 1,
    fast_lut: Lut::new(&LUT_FAST_METALIO),
    ..X4
};
const PICCO: Config = Config {
    border_init: 1,
    gray: Lut::new(&LUT_GRAYSCALE_STICKY),
    fast_seq: 0xdc,
    border_full: 0,
    border_fast: 0,
    border_half: 0,
    border_gray: 0x80,
    gray_power_first: 1,
    fast_lut: Lut::new(&LUT_PICCO_FAST),
    ..X4
};
static YRD: Config = PICCO;
static DEPG: Config = Config {
    fast_lut: Lut::new(&LUT_PICCO_DEPG_CUSTOM_FAST),
    full_lut: Lut::new(&LUT_PICCO_DEPG_FULL),
    half_lut: Lut::new(&LUT_PICCO_DEPG_FULL),
    ..PICCO
};
static OPM: Config = Config {
    border_init: 3,
    ..PICCO
};

const STATE_READER: u16 = 1 << 12;
const STATE_AFTER_READER: u16 = 1 << 13;
const STATE_DARK: u16 = 1 << 14;
#[cfg(not(feature = "ssd1677-resident"))]
const STATE_GRAY_PENDING: u16 = 1 << 15;
const STATE_MIRROR_X: u16 = 1 << 0;
const STATE_MIRROR_Y: u16 = 1 << 1;
const STATE_FAST_DU: u16 = 1 << 2;
const STATE_PENDING_SYNC: u16 = 1 << 3;
const STATE_NEEDS_GRAY_CLEAR: u16 = 1 << 4;
const STATE_ABSOLUTE_INPUT: u16 = 1 << 5;
const STATE_SCREEN_ON: u16 = 1 << 6;
const STATE_IN_GRAY: u16 = 1 << 7;
const STATE_CUSTOM_LUT: u16 = 1 << 8;
const STATE_PENDING_OFF: u16 = 1 << 9;
const STATE_INITIAL_FULL: u16 = 1 << 10;
const STATE_DIAGNOSTICS: u16 = 1 << 11;

#[cfg(not(feature = "ssd1677-resident"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum History {
    Empty,
    PiccoImage,
    TurnUnknown,
    TurnFrame,
    TurnMasks,
    TurnMasksWithoutFrame,
}

pub struct Ssd1677 {
    cfg: &'static Config,
    pub width: u16,
    pub height: u16,
    state_flags: u16,
    variant: u8,
    #[cfg(not(feature = "ssd1677-resident"))]
    history: History,
    #[cfg(not(feature = "ssd1677-resident"))]
    old: crate::retained::Plane,
    #[cfg(not(feature = "ssd1677-resident"))]
    mask: crate::retained::Plane,
}
impl Ssd1677 {
    fn has(&self, flag: u16) -> bool {
        self.state_flags & flag != 0
    }
    fn set(&mut self, flag: u16, value: bool) {
        if value {
            self.state_flags |= flag;
        } else {
            self.state_flags &= !flag;
        }
    }

    pub fn new(width: u16, height: u16, variant: u32, flags: u32) -> Option<Self> {
        if width == 0
            || !width.is_multiple_of(8)
            || height == 0
            || u32::from(width / 8) * u32::from(height) > u16::MAX as u32
            || flags & !15 != 0
        {
            return None;
        }
        let cfg = match variant {
            SSD1677_X4 => &X4,
            SSD1677_WS397 => &WS397,
            SSD1677_ONEPAGE => &ONEPAGE,
            SSD1677_STICKY => &STICKY,
            SSD1677_METALIO => &METALIO,
            SSD1677_PICCO_YRD => &YRD,
            SSD1677_PICCO_DEPG => &DEPG,
            SSD1677_PICCO_OPM => &OPM,
            _ => return None,
        };
        Some(Self {
            variant: variant as u8,
            #[cfg(not(feature = "ssd1677-resident"))]
            history: History::Empty,
            #[cfg(not(feature = "ssd1677-resident"))]
            old: crate::retained::Plane::new(usize::from(width / 8) * usize::from(height)),
            #[cfg(not(feature = "ssd1677-resident"))]
            mask: crate::retained::Plane::new(usize::from(width / 8) * usize::from(height)),
            state_flags: if flags & SSD1677_MIRROR_X != 0 {
                STATE_MIRROR_X
            } else {
                0
            } | if flags & SSD1677_MIRROR_Y != 0 {
                STATE_MIRROR_Y
            } else {
                0
            } | if flags & SSD1677_DIAGNOSTICS != 0 {
                STATE_DIAGNOSTICS
            } else {
                0
            } | if flags & SSD1677_FAST_DU != 0 {
                STATE_FAST_DU
            } else {
                0
            },
            cfg,
            width,
            height,
        })
    }
    /// # Safety
    /// The descriptor and every non-null LUT must remain readable and immutable until drop.
    pub unsafe fn with_config(mut self, cfg: &'static Config) -> Option<Self> {
        if !cfg.valid() {
            return None;
        }
        self.cfg = cfg;
        self.variant = SSD1677_X4 as u8;
        self.set(STATE_FAST_DU, false);
        Some(self)
    }
    pub fn gray_fallback(&self) -> bool {
        self.cfg.overlay == 0 && self.cfg.absolute == 0
    }
    pub fn frame_size(&self) -> usize {
        usize::from(self.width / 8) * usize::from(self.height)
    }
    pub fn capabilities(&self, mode: u32) -> u32 {
        CAP_ASYNC_DISPLAY
            | match mode {
                0 if self.cfg.overlay != 0 => CAP_OVERLAY | CAP_STRIPS | CAP_ASYNC_BASE,
                1 if self.cfg.absolute != 0 => CAP_ABSOLUTE | CAP_COMBINED | CAP_STRIPS,
                _ => 0,
            }
    }
    fn profile(&self) -> u32 {
        if cfg!(feature = "ssd1677-resident") {
            SSD1677_X4
        } else {
            u32::from(self.variant)
        }
    }
    fn picco(&self) -> bool {
        matches!(
            self.profile(),
            SSD1677_PICCO_YRD | SSD1677_PICCO_DEPG | SSD1677_PICCO_OPM
        )
    }
    pub fn reader(&mut self, reading: bool) {
        self.set(STATE_READER, reading);
    }
    pub fn background(&mut self, dark: bool) {
        self.set(STATE_DARK, dark);
    }
    #[cfg(not(feature = "ssd1677-resident"))]
    pub fn init_history(&mut self, memory: &mut impl crate::retained::Psram, turns: bool) {
        self.history = if turns && self.profile() == SSD1677_X4 {
            History::TurnUnknown
        } else {
            History::Empty
        };
        self.set(STATE_GRAY_PENDING, false);
        if self.picco() {
            if self.old.ensure(memory) {
                self.old.bytes_mut().fill(255);
            }
            if self.mask.ensure(memory) {
                self.mask.bytes_mut().fill(0);
            }
        }
    }
    /// # Safety
    /// Use the allocator that supplied both planes.
    #[cfg(not(feature = "ssd1677-resident"))]
    pub unsafe fn release(&mut self, memory: &mut impl crate::retained::Psram) {
        self.old.release(memory);
        self.mask.release(memory);
    }
    fn picco_init(&mut self, bus: &mut impl Bus) {
        const INIT: &[(u8, &[u8])] = &[
            (1, &[1, 0x8f, 2]),
            (0x11, &[1]),
            (0x44, &[0, 0, 3, 0x1f]),
            (0x45, &[1, 0x8f, 0, 0]),
            (0x4e, &[0, 0]),
            (0x4f, &[1, 0x8f]),
            (0x3c, &[1]),
            (0x21, &[0, 0]),
            (0x0c, &[0xae, 0xc7, 0xc3, 0xc0, 0x80]),
            (0x18, &[0x80]),
        ];
        const OPM_INIT: &[(u8, &[u8])] = &[
            (1, &[0xdf, 1, 2]),
            (0x11, &[0]),
            (0x44, &[0x1f, 3, 0, 0]),
            (0x45, &[0xdf, 1, 0, 0]),
            (0x18, &[0x80]),
            (0x0c, &[0xae, 0xc7, 0xc3, 0xc0, 0x80]),
            (0x22, &[0xf7]),
            (0x3c, &[3]),
            (0x46, &[0xe7]),
        ];
        let opm = self.profile() == SSD1677_PICCO_OPM;
        for &(cmd, bytes) in if opm { OPM_INIT } else { INIT } {
            Self::write(bus, cmd, bytes);
        }
        self.set(STATE_SCREEN_ON, false);
        self.set(STATE_INITIAL_FULL, !opm);
        if opm {
            bus.busy_wait(0, TAG_SSD_OPM_FILL);
            self.restore_full_window(bus);
            self.fill(bus, 0x24, 255);
            bus.cmd(0x20);
            bus.refresh_wait(TAG_SSD_OPM_WHITE);
            Self::reg(bus, 0x3c, 0x80);
        }
    }
    pub fn begin(&mut self, bus: &mut impl Bus) {
        bus.reset(0);
        bus.cmd(0x12);
        bus.delay_ms(10);
        bus.busy_wait(0, TAG_SSD_SOFT_RESET);
        if self.picco() {
            self.picco_init(bus);
            return;
        }
        Self::reg(bus, 0x18, 0x80);
        bus.cmd(0x0c);
        for b in self.cfg.booster {
            bus.data8(b);
        }
        bus.cmd(0x01);
        Self::word(bus, self.height - 1);
        bus.data8(self.cfg.scan | u8::from(self.has(STATE_MIRROR_Y)));
        Self::reg(bus, 0x3c, self.cfg.border_init);
        self.area(bus, 0, 0, self.width, self.height);
        Self::reg(bus, 0x46, 0xf7);
        bus.busy_wait(0, TAG_SSD_AUTO_BW);
        Self::reg(bus, 0x47, 0xf7);
        bus.busy_wait(0, TAG_SSD_AUTO_RED);
        self.set(STATE_SCREEN_ON, false);
        self.set(
            STATE_INITIAL_FULL,
            self.cfg.full_seq != 0 || self.profile() == SSD1677_ONEPAGE,
        );
    }
    fn reg(bus: &mut impl Bus, command: u8, value: u8) {
        bus.cmd(command);
        bus.data8(value);
    }
    fn word(bus: &mut impl Bus, v: u16) {
        bus.data8(v as u8);
        bus.data8((v >> 8) as u8);
    }
    fn area(&self, bus: &mut impl Bus, x: u16, y: u16, width: u16, height: u16) {
        let hi = x.wrapping_add(width).wrapping_sub(1);
        let (start, end) = if self.has(STATE_MIRROR_X) {
            (hi, x)
        } else {
            (x, hi)
        };
        let y = self.height.wrapping_sub(y).wrapping_sub(height);
        let top = y.wrapping_add(height).wrapping_sub(1);
        Self::reg(bus, 0x11, u8::from(!self.has(STATE_MIRROR_X)));
        bus.cmd(0x44);
        Self::word(bus, start);
        Self::word(bus, end);
        bus.cmd(0x45);
        Self::word(bus, top);
        Self::word(bus, y);
        bus.cmd(0x4e);
        Self::word(bus, start);
        bus.cmd(0x4f);
        Self::word(bus, top);
    }
    fn write(bus: &mut impl Bus, command: u8, data: &[u8]) {
        bus.cmd(command);
        bus.data_span(data);
    }
    fn write_ram(&self, bus: &mut impl Bus, command: u8, data: &[u8]) {
        if self.has(STATE_DIAGNOSTICS) && !data.is_empty() {
            let info = u32::from(command)
                | (u32::from(data[0]) << 8)
                | (u32::from(data[data.len() / 2]) << 16);
            #[cfg(not(feature = "ssd1677-resident"))]
            let info = info | (u32::from(data.as_ptr() == self.old.bytes().as_ptr()) << 24);
            let zeros = data.iter().filter(|&&v| v == 0).count();
            let ones = data.iter().filter(|&&v| v == 255).count();
            bus.diagnostic(
                DIAG_SSD_RAM,
                info,
                data.len() as u32,
                zeros as u32,
                ones as u32,
            );
        }
        Self::write(bus, command, data);
    }
    fn write_frame(
        &self,
        bus: &mut impl Bus,
        command: u8,
        frame: &mut Frame<'_>,
    ) -> Result<(), u32> {
        #[cfg(feature = "ssd1677-resident")]
        if frame.resident {
            let rect = Window {
                x: 0,
                y: 0,
                width: self.width,
                height: self.height,
            };
            return self.write_resident(bus, command, frame, rect, false);
        }
        let Some(source) = frame.source() else {
            self.write_ram(bus, command, frame.bytes());
            return Ok(());
        };
        let stride = usize::from(self.width / 8);
        let mut y = 0;
        while y < self.height {
            let rows = source.rows().min(self.height - y);
            if rows == 0 {
                return Err(INVALID);
            }
            let data = source.paint(y, rows)?;
            if data.len() != stride * usize::from(rows) {
                return Err(INVALID);
            }
            self.area(bus, 0, y, self.width, rows);
            bus.cmd(command);
            bus.txn_begin();
            bus.txn_write(data);
            bus.txn_end();
            y += rows;
        }
        self.area(bus, 0, 0, self.width, self.height);
        Ok(())
    }
    #[cfg(feature = "ssd1677-resident")]
    fn write_resident(
        &self,
        bus: &mut impl Bus,
        command: u8,
        frame: &mut Frame<'_>,
        rect: Window,
        invert: bool,
    ) -> Result<(), u32> {
        let source = frame.source().ok_or(INVALID)?;
        let stride = usize::from(self.width / 8);
        let left = usize::from(rect.x / 8);
        let width = usize::from(rect.width / 8);
        let mut y = 0;
        let mut selected = false;
        if rect.width == 0 || rect.height == 0 {
            Self::write(bus, command, &[]);
            return Ok(());
        }
        let end = rect.y + rect.height;
        while y < end {
            let count = source.rows().min(self.height - y);
            let pixels = match source.paint(y, count) {
                Ok(data) if count > 0 && data.len() == usize::from(count) * stride => data,
                _ => {
                    if selected {
                        bus.txn_end();
                    }
                    return Err(INVALID);
                }
            };
            // Producers replay native bands, including the prevalidated first band.
            let first = rect.y.saturating_sub(y).min(count);
            let last = (end - y).min(count);
            if first == last {
                y += count;
                continue;
            }
            let pixels = &pixels[usize::from(first) * stride..usize::from(last) * stride];
            if !selected {
                bus.cmd(command);
                bus.txn_begin();
                selected = true;
            }
            if invert {
                let mut chunk = [0u8; 128];
                for input in pixels.chunks(chunk.len()) {
                    for (out, value) in chunk.iter_mut().zip(input) {
                        *out = !value;
                    }
                    bus.txn_write(&chunk[..input.len()]);
                }
            } else if width == stride {
                bus.txn_write(pixels);
            } else {
                for row in pixels.chunks_exact(stride) {
                    bus.txn_write(&row[left..left + width]);
                }
            }
            y += count;
        }
        bus.txn_end();
        Ok(())
    }

    fn fill(&self, bus: &mut impl Bus, command: u8, byte: u8) {
        let chunk = [byte; 128];
        bus.cmd(command);
        bus.txn_begin();
        for _ in 0..self.height {
            let mut remaining = usize::from(self.width / 8);
            while remaining != 0 {
                let n = remaining.min(chunk.len());
                bus.txn_write(&chunk[..n]);
                remaining -= n;
            }
        }
        bus.txn_end();
    }
    pub fn set_lut(&mut self, bus: &mut impl Bus, data: Option<&[u8]>) {
        let Some(data) = data else {
            self.set(STATE_CUSTOM_LUT, false);
            return;
        };
        if data.len() < 110 {
            return;
        }
        if self.has(STATE_DIAGNOSTICS) {
            bus.diagnostic(
                DIAG_SSD_LUT,
                data[0].into(),
                data[50].into(),
                data[109].into(),
                0,
            );
        }
        bus.cmd(0x32);
        for b in &data[..105] {
            bus.data8(*b);
        }
        Self::reg(bus, 0x03, data[105]);
        bus.cmd(0x04);
        for b in &data[106..109] {
            bus.data8(*b);
        }
        Self::reg(bus, 0x2c, data[109]);

        self.set(STATE_CUSTOM_LUT, true);
    }
    fn refresh(&mut self, bus: &mut impl Bus, mode: Refresh, turn_off: bool, deferred: bool) {
        self.set(STATE_PENDING_OFF, false);
        let start = if self.has(STATE_DIAGNOSTICS) {
            bus.clock_ms()
        } else {
            0
        };
        Self::reg(bus, 0x21, if mode == Refresh::Fast { 0 } else { 0x40 });
        if self.cfg.second_control != 0 {
            bus.data8(0);
        }
        if (self.cfg.restore_temp != 0) && mode != Refresh::Half {
            Self::reg(bus, 0x18, 0x80);
        }
        let reading = self.has(STATE_READER) || self.has(STATE_AFTER_READER);
        self.set(STATE_AFTER_READER, self.has(STATE_READER));
        let lut = match mode {
            Refresh::Fast if reading && self.picco() && self.profile() != SSD1677_PICCO_DEPG => {
                None
            }
            Refresh::Fast => self.cfg.fast_lut.bytes(),
            Refresh::Half => self.cfg.half_lut.bytes(),
            Refresh::Full => self.cfg.full_lut.bytes(),
        };
        let board_lut = lut.is_some() && !self.has(STATE_CUSTOM_LUT);
        if board_lut {
            self.set_lut(bus, lut);
            if mode == Refresh::Fast && self.cfg.border_fast != 0 {
                Self::reg(bus, 0x3c, self.cfg.border_fast);
            }
        }
        let seq = match mode {
            Refresh::Fast if reading && self.picco() => 0xdf,
            Refresh::Fast if self.has(STATE_FAST_DU) => 0,
            Refresh::Fast => self.cfg.fast_seq,
            Refresh::Half if self.cfg.half_seq != 0 => self.cfg.half_seq,
            _ => self.cfg.full_seq,
        };
        if self.picco() && (board_lut || !self.has(STATE_CUSTOM_LUT)) {
            let mut control = seq;
            if board_lut {
                control &= !0x10;
            }
            if mode == Refresh::Half {
                Self::reg(bus, 0x1a, self.cfg.half_temp);
            }
            if !turn_off {
                control &= 0xfc;
            }
            if self.has(STATE_SCREEN_ON) {
                control &= 0x3f;
            }
            Self::reg(bus, 0x22, control);
            bus.cmd(0x20);
            if !deferred {
                bus.refresh_wait(TAG_SSD_REFRESH);
            }
            self.set(STATE_SCREEN_ON, control & 3 == 0);
            if board_lut {
                self.set_lut(bus, None);
            }
            return;
        }
        if seq != 0 && !self.has(STATE_CUSTOM_LUT) {
            let border = match mode {
                Refresh::Fast => self.cfg.border_fast,
                Refresh::Half if self.cfg.border_half != 0 => self.cfg.border_half,
                _ => self.cfg.border_full,
            };
            if border != 0 {
                Self::reg(bus, 0x3c, border);
            }
            if mode == Refresh::Half {
                Self::reg(bus, 0x1a, self.cfg.half_temp);
            }
            Self::reg(bus, 0x22, seq);
            bus.cmd(0x20);
            if !deferred {
                bus.refresh_wait(63);
            }
            self.set(STATE_SCREEN_ON, seq & 3 == 0);
            self.set(STATE_PENDING_OFF, turn_off && self.has(STATE_SCREEN_ON));
            self.refresh_diagnostic(bus, mode, start, seq, true);
            return;
        }
        if board_lut && mode != Refresh::Fast {
            let mut control = 0xe4;
            if mode == Refresh::Half {
                Self::reg(bus, 0x1a, self.cfg.half_temp);
                control = 0xc4;
            }
            if turn_off {
                control |= 3;
            }
            self.set(STATE_SCREEN_ON, !turn_off);
            Self::reg(bus, 0x22, control);
            bus.cmd(0x20);
            if !deferred {
                bus.refresh_wait(63);
            }
            self.set_lut(bus, None);
            return;
        }
        let mut control = if self.has(STATE_SCREEN_ON) { 0 } else { 0xc0 };
        self.set(STATE_SCREEN_ON, !turn_off);
        if turn_off {
            control |= 3;
        }
        match mode {
            Refresh::Full => control |= 0x34,
            Refresh::Half => {
                Self::reg(bus, 0x1a, self.cfg.half_temp);
                control |= 0xd4;
            }
            Refresh::Fast if self.has(STATE_CUSTOM_LUT) => {
                control = 0xcc | if turn_off { 3 } else { 0 }
            }
            Refresh::Fast => control |= 0x1c,
        }
        Self::reg(bus, 0x22, control);
        bus.cmd(0x20);
        if !deferred {
            bus.refresh_wait(63);
        }
        if board_lut {
            self.set_lut(bus, None);
        }
        self.refresh_diagnostic(bus, mode, start, control, false);
    }
    fn refresh_diagnostic(
        &self,
        bus: &mut impl Bus,
        mode: Refresh,
        start: u32,
        control: u8,
        sequence: bool,
    ) {
        if self.has(STATE_DIAGNOSTICS) {
            let elapsed = bus.clock_ms().wrapping_sub(start);
            bus.diagnostic(
                DIAG_SSD_REFRESH,
                mode as u32,
                elapsed,
                u32::from(control),
                u32::from(sequence),
            );
        }
    }
    fn power_on(&mut self, bus: &mut impl Bus) {
        if self.has(STATE_SCREEN_ON) {
            return;
        }
        Self::reg(bus, 0x22, 0xc0);
        bus.cmd(0x20);
        bus.busy_wait(0, TAG_SSD_GRAY_POWER_ON);
        self.set(STATE_SCREEN_ON, true);
    }
    fn power_off(&mut self, bus: &mut impl Bus, settle_ms: u32) {
        if !self.has(STATE_SCREEN_ON) {
            return;
        }
        Self::reg(bus, 0x3c, self.cfg.border_init);
        Self::reg(bus, 0x22, 3);
        bus.cmd(0x20);
        bus.delay_ms(settle_ms);
        bus.busy_wait(0, TAG_SSD_POWER_DOWN);
        self.set(STATE_SCREEN_ON, false);
    }
    pub fn power_off_between_frames(&mut self, bus: &mut impl Bus) {
        self.power_off(bus, 1);
    }
    pub fn sleep(&mut self, bus: &mut impl Bus) {
        self.power_off(bus, 200);
        Self::reg(bus, 0x10, if self.picco() { 1 } else { 3 });
        #[cfg(not(feature = "ssd1677-resident"))]
        {
            if self.history == History::PiccoImage {
                self.history = History::Empty;
            }
        }
    }
    fn clean_mode(&self) -> Refresh {
        if self.cfg.half_seq != 0 {
            Refresh::Half
        } else {
            Refresh::Full
        }
    }
    pub fn display(
        &mut self,
        bus: &mut impl Bus,
        frame: &[u8],
        previous: Option<&[u8]>,
        mode: Refresh,
        turn_off: bool,
        deferred: bool,
    ) {
        let _ = self.display_frame(
            bus,
            &mut Frame::buffered(frame),
            previous,
            mode,
            turn_off,
            deferred,
        );
    }
    pub fn display_frame(
        &mut self,
        bus: &mut impl Bus,
        frame: &mut Frame<'_>,
        previous: Option<&[u8]>,
        mut mode: Refresh,
        turn_off: bool,
        deferred: bool,
    ) -> Result<(), u32> {
        // A streamed picture has no complete host span for Picco history.
        // The strip adapter retries synchronously with its buffered source.
        if self.picco() && frame.is_streamed() {
            return Err(UNSUPPORTED);
        }
        let cold = self.has(STATE_INITIAL_FULL);
        #[cfg(not(feature = "ssd1677-resident"))]
        {
            if self.history == History::PiccoImage {
                self.history = History::Empty;
            }
            if self.has(STATE_GRAY_PENDING) && self.old.allocated() && self.mask.allocated() {
                crate::ssd::correct_old(self.old.bytes_mut(), self.mask.bytes(), frame.bytes());
                self.set(STATE_IN_GRAY, false);
            }
            self.set(STATE_GRAY_PENDING, false);
        }
        self.set(STATE_PENDING_SYNC, (self.cfg.black_pulse != 0) && deferred);
        if self.has(STATE_NEEDS_GRAY_CLEAR) {
            if mode == Refresh::Fast {
                mode = self.clean_mode();
            }
            self.set(STATE_NEEDS_GRAY_CLEAR, false);
        }
        if self.has(STATE_INITIAL_FULL) {
            if self.picco() {
                mode = Refresh::Full;
            } else if mode == Refresh::Fast {
                mode = if self.profile() == SSD1677_ONEPAGE {
                    Refresh::Half
                } else {
                    self.clean_mode()
                };
            }
            self.set(STATE_INITIAL_FULL, false);
        } else if !turn_off && !self.has(STATE_SCREEN_ON) && self.cfg.full_seq == 0 {
            mode = Refresh::Half;
        }
        if self.has(STATE_IN_GRAY) {
            self.set(STATE_IN_GRAY, false);
            if mode == Refresh::Fast {
                mode = Refresh::Half;
            }
        }
        #[cfg(not(feature = "ssd1677-resident"))]
        if self.turns() && !frame.is_streamed() && mode == Refresh::Fast {
            if self.has(STATE_READER) && !self.has(STATE_CUSTOM_LUT) {
                let old = previous.or_else(|| {
                    matches!(self.history, History::TurnFrame | History::TurnMasks)
                        .then(|| self.old.bytes())
                });
                if let Some(old) = old {
                    self.turn(bus, frame.bytes(), old);
                    self.set(STATE_PENDING_SYNC, false);
                    self.set(STATE_AFTER_READER | STATE_SCREEN_ON, true);
                    self.remember(frame.bytes(), true);
                    self.set(STATE_PENDING_OFF, turn_off);
                    if !deferred {
                        bus.refresh_wait(TAG_SSD_REFRESH);
                        self.finish_power_off(bus);
                    }
                    return Ok(());
                }
            }
            if self.history == History::TurnMasksWithoutFrame {
                mode = Refresh::Half;
            }
            self.sync_turn(bus);
        }
        self.area(bus, 0, 0, self.width, self.height);
        if (self.cfg.black_pulse != 0) && mode == Refresh::Half {
            if cold {
                self.fill(bus, 0x26, 0xff);
            } else if let Some(previous) = previous {
                self.write_ram(bus, 0x26, previous);
            }
            self.fill(bus, 0x24, 0);
            self.refresh(bus, Refresh::Fast, false, false);
            self.area(bus, 0, 0, self.width, self.height);
            self.fill(bus, 0x24, 0);
            self.fill(bus, 0x26, 0);
            self.write_frame(bus, 0x24, frame)?;
            self.refresh(bus, Refresh::Fast, turn_off, deferred);
        } else {
            self.write_frame(bus, 0x24, frame)?;
            #[cfg(not(feature = "ssd1677-resident"))]
            let previous = if self.picco() && self.old.allocated() {
                Some(self.old.bytes())
            } else {
                previous
            };
            if mode != Refresh::Fast {
                if self.picco() {
                    self.restore_full_window(bus);
                }
                self.write_frame(bus, 0x26, frame)?;
            } else if self.has(STATE_DARK) && self.profile() == SSD1677_PICCO_DEPG {
                self.restore_full_window(bus);
                bus.cmd(0x26);
                let mut chunk = [0; 128];
                for bytes in frame.bytes().chunks(128) {
                    for (out, byte) in chunk.iter_mut().zip(bytes) {
                        *out = !*byte;
                    }
                    bus.data_span(&chunk[..bytes.len()]);
                }
            } else if let Some(previous) = previous {
                if self.picco() {
                    self.restore_full_window(bus);
                }
                self.write_ram(bus, 0x26, previous);
            }
            self.refresh(bus, mode, turn_off, deferred);
        }
        #[cfg(not(feature = "ssd1677-resident"))]
        if self.turns() && !frame.is_streamed() {
            self.remember(frame.bytes(), false);
        }
        if (previous.is_none() || (self.cfg.black_pulse != 0)) && !deferred && !self.picco() {
            self.sync_frame(bus, frame)?;
        }
        if !deferred {
            #[cfg(not(feature = "ssd1677-resident"))]
            if self.picco() && self.old.allocated() {
                self.old.bytes_mut().copy_from_slice(frame.bytes());
            }
            self.finish_power_off(bus);
        }
        Ok(())
    }
    fn sync(&self, bus: &mut impl Bus, frame: &[u8]) {
        let _ = self.sync_frame(bus, &mut Frame::buffered(frame));
    }
    fn sync_frame(&self, bus: &mut impl Bus, frame: &mut Frame<'_>) -> Result<(), u32> {
        self.area(bus, 0, 0, self.width, self.height);
        self.write_frame(bus, 0x24, frame)?;
        self.write_frame(bus, 0x26, frame)
    }
    fn finish_power_off(&mut self, bus: &mut impl Bus) {
        if self.has(STATE_PENDING_OFF) {
            self.set(STATE_PENDING_OFF, false);
            self.power_off(bus, 200);
        }
    }
    pub fn finish(&mut self, bus: &mut impl Bus, frame: Option<&[u8]>) {
        bus.refresh_wait(63);
        #[cfg(not(feature = "ssd1677-resident"))]
        if let Some(frame) = frame.filter(|_| self.picco() && self.old.allocated()) {
            self.old.bytes_mut().copy_from_slice(frame);
        }
        if self.has(STATE_PENDING_SYNC) {
            if let Some(frame) = frame {
                self.sync(bus, frame);
            }
        }
        self.set(STATE_PENDING_SYNC, false);
        self.finish_power_off(bus);
    }
    pub fn finish_frame(&mut self, bus: &mut impl Bus, frame: &mut Frame<'_>) -> Result<(), u32> {
        bus.refresh_wait(63);
        if self.has(STATE_PENDING_SYNC) {
            self.sync_frame(bus, frame)?;
        }
        self.set(STATE_PENDING_SYNC, false);
        self.finish_power_off(bus);
        Ok(())
    }
    pub fn cleanup_frame(&mut self, bus: &mut impl Bus, frame: &mut Frame<'_>) -> Result<(), u32> {
        self.area(bus, 0, 0, self.width, self.height);
        self.write_frame(bus, 0x26, frame)?;
        self.set(STATE_IN_GRAY, false);
        Ok(())
    }
    pub fn display_window(
        &mut self,
        bus: &mut impl Bus,
        allocator: &impl WindowAllocator,
        frame: &[u8],
        previous: Option<&[u8]>,
        rect: Window,
        turn_off: bool,
    ) -> Result<(), WindowAllocationFailed> {
        let Window {
            x,
            y,
            width,
            height,
        } = rect;
        if u32::from(x) + u32::from(width) > u32::from(self.width)
            || u32::from(y) + u32::from(height) > u32::from(self.height)
            || !x.is_multiple_of(8)
            || !width.is_multiple_of(8)
        {
            return Ok(());
        }
        if width == 0 || height == 0 {
            return Ok(());
        }
        if self.picco() {
            self.display(bus, frame, previous, Refresh::Fast, turn_off, false);
            return Ok(());
        }
        if self.has(STATE_IN_GRAY) || self.has(STATE_NEEDS_GRAY_CLEAR) {
            self.display(bus, frame, None, self.clean_mode(), turn_off, false);
            return Ok(());
        }
        #[cfg(not(feature = "ssd1677-resident"))]
        self.sync_turn(bus);
        let size = usize::from(width / 8) * usize::from(height);
        // The C++ window path retains the current packed window through refresh,
        // but releases the previous packed window immediately after its upload.
        let mut current = allocator
            .allocate(size)
            .ok_or(WindowAllocationFailed { bytes: size })?;
        self.pack_window(frame, current.as_mut(), rect);
        self.area(bus, x, y, width, height);
        self.write_ram(bus, 0x24, current.as_ref());
        if let Some(previous) = previous {
            let mut old = allocator
                .allocate(size)
                .ok_or(WindowAllocationFailed { bytes: size })?;
            self.pack_window(previous, old.as_mut(), rect);
            self.write_ram(bus, 0x26, old.as_ref());
        }
        self.refresh(bus, Refresh::Fast, turn_off, false);
        #[cfg(not(feature = "ssd1677-resident"))]
        if self.history == History::TurnFrame {
            for row in y..y + height {
                let start = usize::from(row) * usize::from(self.width / 8) + usize::from(x / 8);
                let range = start..start + usize::from(width / 8);
                self.old.bytes_mut()[range.clone()].copy_from_slice(&frame[range]);
            }
        }
        if previous.is_none() {
            self.area(bus, x, y, width, height);
            self.write_ram(bus, 0x24, current.as_ref());
            self.write_ram(bus, 0x26, current.as_ref());
        }
        self.finish_power_off(bus);
        Ok(())
    }
    #[cfg(feature = "ssd1677-resident")]
    pub fn resident_window(
        &mut self,
        bus: &mut impl Bus,
        frame: &mut Frame<'_>,
        rect: Window,
        turn_off: bool,
    ) -> Result<(), u32> {
        if !rect.x.is_multiple_of(8)
            || !rect.width.is_multiple_of(8)
            || u32::from(rect.x) + u32::from(rect.width) > u32::from(self.width)
            || u32::from(rect.y) + u32::from(rect.height) > u32::from(self.height)
        {
            return Ok(());
        }
        if self.has(STATE_IN_GRAY) || self.has(STATE_NEEDS_GRAY_CLEAR) {
            return self.display_frame(bus, frame, None, self.clean_mode(), turn_off, false);
        }
        self.area(bus, rect.x, rect.y, rect.width, rect.height);
        self.write_resident(bus, 0x24, frame, rect, false)?;
        self.refresh(bus, Refresh::Fast, turn_off, false);
        self.area(bus, rect.x, rect.y, rect.width, rect.height);
        self.write_resident(bus, 0x24, frame, rect, false)?;
        self.write_resident(bus, 0x26, frame, rect, false)?;
        self.finish_power_off(bus);
        Ok(())
    }

    fn pack_window(&self, frame: &[u8], output: &mut [u8], rect: Window) {
        let row_bytes = usize::from(rect.width / 8);
        let stride = usize::from(self.width / 8);
        for row in 0..usize::from(rect.height) {
            let source = (usize::from(rect.y) + row) * stride + usize::from(rect.x / 8);
            output[row * row_bytes..(row + 1) * row_bytes]
                .copy_from_slice(&frame[source..source + row_bytes]);
        }
    }
    pub fn seed(&mut self, bus: &mut impl Bus, frame: &[u8]) {
        #[cfg(not(feature = "ssd1677-resident"))]
        if self.turns() {
            self.remember(frame, false);
        }
        self.area(bus, 0, 0, self.width, self.height);
        self.write_ram(bus, 0x26, frame);
    }
    pub fn begin_gray(
        &mut self,
        bus: &mut impl Bus,
        frame: &[u8],
        mode: u32,
        fallback: Refresh,
        turn_off: bool,
    ) {
        #[cfg(not(feature = "ssd1677-resident"))]
        {
            if self.history == History::PiccoImage {
                self.history = History::Empty;
            }
        }
        self.set(STATE_ABSOLUTE_INPUT, mode == 1);
        if !self.has(STATE_ABSOLUTE_INPUT) {
            self.display(bus, frame, None, fallback, turn_off, false);
        }
    }
    pub fn begin_overlay_frame(
        &mut self,
        bus: &mut impl Bus,
        frame: &mut Frame<'_>,
        fallback: Refresh,
        turn_off: bool,
    ) -> Result<(), u32> {
        self.set(STATE_ABSOLUTE_INPUT, false);
        self.display_frame(bus, frame, None, fallback, turn_off, false)
    }
    #[cfg(feature = "ssd1677-resident")]
    pub fn resident_gray_plane(
        &self,
        bus: &mut impl Bus,
        frame: &mut Frame<'_>,
        msb: bool,
    ) -> Result<(), u32> {
        self.area(bus, 0, 0, self.width, self.height);
        self.write_resident(
            bus,
            if msb { 0x26 } else { 0x24 },
            frame,
            Window {
                x: 0,
                y: 0,
                width: self.width,
                height: self.height,
            },
            self.has(STATE_ABSOLUTE_INPUT),
        )
    }

    pub fn gray_strip(&mut self, bus: &mut impl Bus, msb: bool, rows: &[u8], y: u16, height: u16) {
        #[cfg(not(feature = "ssd1677-resident"))]
        self.sync_turn(bus);
        if height == 0 {
            return;
        }
        #[cfg(not(feature = "ssd1677-resident"))]
        if self.picco() {
            let start = usize::from(y) * usize::from(self.width / 8);
            let plane = match (self.has(STATE_ABSOLUTE_INPUT), msb) {
                (true, true) => Some(&mut self.old),
                (true, false) | (false, true) => Some(&mut self.mask),
                _ => None,
            };
            if let Some(p) = plane.filter(|p| p.allocated()) {
                p.bytes_mut()[start..start + rows.len()].copy_from_slice(rows);
            }
        }
        self.area(bus, 0, y, self.width, height);
        let cmd = if msb { 0x26 } else { 0x24 };
        if !self.has(STATE_ABSOLUTE_INPUT) {
            self.write_ram(bus, cmd, rows);
            return;
        }
        let mut chunk = [0u8; 128];
        bus.cmd(cmd);
        bus.txn_begin();
        for input in rows.chunks(128) {
            for (dst, src) in chunk.iter_mut().zip(input) {
                *dst = !src;
            }
            bus.txn_write(&chunk[..input.len()]);
        }
        bus.txn_end();
    }
    pub fn restore_full_window(&self, bus: &mut impl Bus) {
        self.area(bus, 0, 0, self.width, self.height);
    }
    pub fn gray_display(
        &mut self,
        bus: &mut impl Bus,
        turn_off: bool,
        lut: Option<&[u8]>,
        factory: bool,
    ) {
        #[cfg(not(feature = "ssd1677-resident"))]
        self.before_gray(bus);
        let turn_off = turn_off || self.profile() == SSD1677_WS397;
        self.set(STATE_IN_GRAY, !factory);
        #[cfg(not(feature = "ssd1677-resident"))]
        if self.picco() {
            let history = self.old.allocated() && self.mask.allocated();
            self.history = if factory && self.has(STATE_ABSOLUTE_INPUT) && lut.is_none() && history
            {
                History::PiccoImage
            } else {
                History::Empty
            };
            self.set(STATE_GRAY_PENDING, !factory && lut.is_none() && history);
            self.set(STATE_NEEDS_GRAY_CLEAR, lut.is_some() || !history);
            if !factory && lut.is_none() && self.profile() != SSD1677_PICCO_DEPG {
                Self::reg(bus, 0x21, 0);
                Self::write(bus, 0x32, &LUT_PICCO_YRD_OPM_GRAY);
                Self::reg(bus, 0x1a, self.cfg.half_temp);
                let mut control = 0xc7;
                if self.has(STATE_SCREEN_ON) {
                    control &= 0x3f;
                }
                if !turn_off {
                    control &= 0xfc;
                }
                Self::reg(bus, 0x22, control);
                bus.cmd(0x20);
                bus.refresh_wait(TAG_SSD_PICCO_GRAY);
                self.set(STATE_SCREEN_ON, !turn_off);
                self.set(STATE_ABSOLUTE_INPUT, false);
                return;
            }
        }
        if !factory && lut.is_none() && self.profile() == SSD1677_PICCO_DEPG {
            let mut adjusted = LUT_GRAYSCALE_STICKY;
            for i in [12, 22, 32] {
                adjusted[i] |= 1;
            }
            self.set_lut(bus, Some(&adjusted));
        } else {
            self.set_lut(
                bus,
                lut.or_else(|| {
                    if factory {
                        Some(self.cfg.factory.bytes().unwrap_or(&LUT_FACTORY_QUALITY))
                    } else {
                        self.cfg.gray.bytes()
                    }
                }),
            );
        }
        if self.cfg.border_gray != 0 {
            Self::reg(bus, 0x3c, self.cfg.border_gray);
        }
        if factory {
            Self::reg(bus, 0x21, 0);
            Self::reg(bus, 0x22, 0xcc);
            bus.cmd(0x20);
            bus.refresh_wait(66);
            self.set(STATE_SCREEN_ON, true);
            if turn_off {
                self.power_off(bus, 200);
            }
            self.set(STATE_NEEDS_GRAY_CLEAR, true);
        } else {
            if self.cfg.gray_power_first != 0 {
                self.power_on(bus);
            }
            self.refresh(
                bus,
                Refresh::Fast,
                turn_off || (self.picco() && lut.is_some()),
                false,
            );
        }
        self.set_lut(bus, None);
        self.set(STATE_ABSOLUTE_INPUT, false);
    }
    pub fn cleanup_gray(&mut self, bus: &mut impl Bus, frame: &[u8]) {
        #[cfg(not(feature = "ssd1677-resident"))]
        {
            if self.history == History::PiccoImage {
                self.history = History::Empty;
            }
            if self.old.allocated() {
                self.old.bytes_mut().copy_from_slice(frame);
            }
        }
        self.seed(bus, frame);
        self.set(STATE_IN_GRAY, false);
    }
    pub fn cleanup_empty(&mut self) {
        if self.picco() {
            self.set(STATE_NEEDS_GRAY_CLEAR, true);
        }
    }
    pub fn resync(&mut self) {
        #[cfg(not(feature = "ssd1677-resident"))]
        if self.has(STATE_ABSOLUTE_INPUT) {
            if self.history == History::PiccoImage {
                self.history = History::Empty;
            }
        }
        self.set(STATE_NEEDS_GRAY_CLEAR, true);
        self.set(STATE_ABSOLUTE_INPUT, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_geometry_and_configuration() {
        for (w, h, v, f) in [
            (0, 480, 0, 0),
            (799, 480, 0, 0),
            (800, 0, 0, 0),
            (800, 656, 0, 0),
            (800, 480, 8, 0),
            (800, 480, 0, 16),
        ] {
            assert!(Ssd1677::new(w, h, v, f).is_none());
        }
        for variant in 0..8 {
            for flags in 0..8 {
                let panel = Ssd1677::new(800, 480, variant, flags).unwrap();
                assert_eq!(panel.frame_size(), 48_000);
                assert_eq!(
                    panel.capabilities(0),
                    CAP_ASYNC_DISPLAY | CAP_OVERLAY | CAP_STRIPS | CAP_ASYNC_BASE
                );
                assert_eq!(
                    panel.capabilities(1),
                    CAP_ASYNC_DISPLAY | CAP_ABSOLUTE | CAP_COMBINED | CAP_STRIPS
                );
                assert_eq!(panel.capabilities(2), CAP_ASYNC_DISPLAY);
            }
        }
    }
}

#[cfg(not(feature = "ssd1677-resident"))]
impl Ssd1677 {
    pub fn overlay(&mut self, bus: &mut impl Bus, rect: crate::ssd::Overlay) -> bool {
        if self.history != History::PiccoImage || !rect.valid(self.width, self.height) {
            return false;
        }
        self.set(STATE_ABSOLUTE_INPUT, true);
        for (cmd, plane) in [(0x24, self.mask.bytes()), (0x26, self.old.bytes())] {
            self.restore_full_window(bus);
            bus.cmd(cmd);
            bus.txn_begin();
            let mut chunk = [0; 128];
            for (n, bytes) in plane.chunks(128).enumerate() {
                for (i, b) in bytes.iter().enumerate() {
                    chunk[i] = !rect.apply(n * 128 + i, usize::from(self.width / 8), *b);
                }
                bus.txn_write(&chunk[..bytes.len()]);
            }
            bus.txn_end();
        }
        self.gray_display(bus, true, None, true);
        true
    }
    pub fn begin_text(
        &mut self,
        bus: &mut impl Bus,
        frame: &[u8],
        fallback: Refresh,
        shown: bool,
    ) -> bool {
        if shown && !self.has(STATE_INITIAL_FULL) {
            self.set(STATE_ABSOLUTE_INPUT, false);
            return false;
        }
        let clean = fallback != Refresh::Fast || self.has(STATE_INITIAL_FULL);
        if clean {
            self.display(bus, frame, None, fallback, false, false);
        }
        self.set(STATE_ABSOLUTE_INPUT, false);
        clean
    }
    pub fn cleanup_text(&mut self) {
        self.set(STATE_IN_GRAY, false);
    }
    pub fn text_failed(&mut self) {
        self.set(STATE_INITIAL_FULL, true);
    }
    pub fn restore_ink(&self, bus: &mut impl Bus, ink: &[u8], force: bool) {
        if !force && self.picco() && self.old.allocated() {
            return;
        }
        self.restore_full_window(bus);
        bus.cmd(0x26);
        bus.txn_begin();
        let mut chunk = [0; 128];
        for bytes in ink.chunks(128) {
            for (out, b) in chunk.iter_mut().zip(bytes) {
                *out = !*b;
            }
            bus.txn_write(&chunk[..bytes.len()]);
        }
        bus.txn_end();
    }
    pub fn text(
        &mut self,
        bus: &mut impl Bus,
        text: &mut impl crate::ssd::Text,
        silent: bool,
        off: bool,
        stock: Option<&[u8]>,
    ) -> bool {
        self.before_gray(bus);
        let mut lut = match self.profile() {
            SSD1677_PICCO_DEPG => LUT_PICCO_DEPG_TEXT,
            SSD1677_STICKY => LUT_STICKY_TEXT,
            SSD1677_METALIO => LUT_METALIO_TEXT,
            _ => LUT_X4_TEXT,
        };
        if let Some(stock) = stock {
            lut.copy_from_slice(stock);
        } else if silent {
            lut[10..20].fill(0);
        }
        self.power_on(bus);
        self.restore_full_window(bus);
        self.write_ram(bus, 0x24, text.high());
        self.restore_full_window(bus);
        self.write_ram(bus, 0x26, text.low());
        self.set_lut(bus, Some(&lut));
        Self::reg(bus, 0x3c, 0xc0);
        Self::reg(bus, 0x21, 0);
        Self::reg(bus, 0x22, 0xcc);
        bus.cmd(0x20);
        text.finish([0, 2, 1, 3].map(|row| {
            let mut dose = 0;
            for g in 0..10 {
                let levels = lut[row * 10 + g];
                let repeats = i32::from(lut[54 + g * 5]) + 1;
                for phase in 0..4 {
                    let frames = i32::from(lut[50 + g * 5 + phase]) * repeats;
                    match (levels >> (6 - 2 * phase)) & 3 {
                        1 => dose += frames,
                        2 => dose -= frames,
                        _ => {}
                    }
                }
            }
            dose
        }));
        bus.refresh_wait(TAG_SSD_TEXT);
        if bus.busy_level() != 0 {
            self.text_failed();
            return false;
        }
        self.set(STATE_SCREEN_ON | STATE_IN_GRAY, true);
        self.set(
            STATE_INITIAL_FULL | STATE_NEEDS_GRAY_CLEAR | STATE_CUSTOM_LUT,
            false,
        );
        if self.old.allocated() && self.mask.allocated() {
            self.old.bytes_mut().copy_from_slice(text.base());
            text.mask(self.mask.bytes_mut());
            self.set(STATE_GRAY_PENDING, true);
        }
        if off {
            self.power_off(bus, if self.picco() { 1 } else { 200 });
        }
        true
    }
}

#[cfg(not(feature = "ssd1677-resident"))]
impl Ssd1677 {
    fn turns(&self) -> bool {
        !matches!(self.history, History::Empty | History::PiccoImage)
    }
    pub fn reserve_turn(&mut self, memory: &mut impl crate::retained::Psram) {
        // Picco and X4 are exclusive. Reuse the Picco plane slot on Pro and Classic.
        if self.turns() && !self.old.allocated() && self.old.ensure(memory) {
            self.old.bytes_mut().fill(0xff);
        }
    }
    fn remember(&mut self, frame: &[u8], masks: bool) {
        self.history = if self.old.allocated() {
            self.old.bytes_mut().copy_from_slice(frame);
            if masks {
                History::TurnMasks
            } else {
                History::TurnFrame
            }
        } else if masks {
            History::TurnMasksWithoutFrame
        } else {
            History::TurnUnknown
        };
    }
    fn sync_turn(&mut self, bus: &mut impl Bus) {
        match self.history {
            History::TurnMasks => {
                self.sync(bus, self.old.bytes());
                self.history = History::TurnFrame;
            }
            History::TurnMasksWithoutFrame => self.history = History::TurnUnknown,
            _ => {}
        }
    }
    fn before_gray(&mut self, bus: &mut impl Bus) {
        if self.turns() {
            self.sync_turn(bus);
            self.history = History::TurnUnknown;
        }
    }
    fn turn(&self, bus: &mut impl Bus, frame: &[u8], old: &[u8]) {
        Self::reg(
            bus,
            0x22,
            if self.has(STATE_SCREEN_ON) {
                0xb8
            } else {
                0xf8
            },
        );
        bus.cmd(0x20);
        bus.busy_wait(0, TAG_SSD_TURN);
        bus.cmd(0x32);
        bus.data_span(&[0; 10]);
        if self.cfg.border_fast != 0 {
            Self::reg(bus, 0x3c, self.cfg.border_fast);
        }
        for cmd in [0x24, 0x26] {
            self.restore_full_window(bus);
            bus.cmd(cmd);
            bus.txn_begin();
            let mut chunk = [0; 128];
            for (new, prev) in frame.chunks(128).zip(old.chunks(128)) {
                for (byte, (&now, &was)) in chunk.iter_mut().zip(new.iter().zip(prev)) {
                    *byte = if cmd == 0x24 { now & !was } else { was & !now };
                }
                bus.txn_write(&chunk[..new.len()]);
            }
            bus.txn_end();
        }
        Self::reg(bus, 0x21, 0);
        if self.cfg.second_control != 0 {
            bus.data8(0);
        }
        Self::reg(bus, 0x22, 0xcc);
        bus.cmd(0x20);
    }
}
