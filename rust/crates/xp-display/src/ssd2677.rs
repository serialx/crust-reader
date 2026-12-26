#![allow(unsafe_code)]
//! SSD2677 Picco/Sticky command policy, ported from SDK ebbd3f59a.
use crate::{
    retained::{Plane, Psram},
    ssd::{correct_old, Overlay},
    ssd2677_luts as lut, Bus,
};

pub const TAG_RESET: u32 = 90;
pub const TAG_INIT: u32 = 91;
pub const TAG_LATCH: u32 = 92;
pub const TAG_ON: u32 = 93;
pub const TAG_OFF: u32 = 94;
pub const TAG_REFRESH: u32 = 95;

// BusyPolarity values consumed by the SDK's EpdBus::waitBusy.
const ACTIVE_LOW: u32 = 1;
const ACTIVE_LOW_READY: u32 = 4;

// Picco build 2912 DROM 0x3c8246b4; Sticky v1.2.0 DROM 0x3c292494.
const PICCO_INIT: &[(u8, &[u8])] = &[
    (0x00, &[0x27, 0x09]),
    (0x83, &[0, 0, 3, 0x1f, 0, 0xc8, 2, 0xa8, 1]),
    (0x01, &[7, 0xf0, 0x22, 0x20, 0x78, 0x22]),
    (0x06, &[0x0f, 0x8b, 0x93, 0xc1]),
    (0xe7, &[0xc1]),
    (0x50, &[0x77]),
    (0x62, &[0x98, 0x98, 0x98, 0x75, 0xca, 0xb2, 0x98, 0x7e]),
    (0xe0, &[0x10]),
    (0x65, &[0, 0, 0, 0]),
    (0x30, &[4]),
    (0x82, &[0x28]),
    (0xe9, &[1]),
];
const STICKY_INIT: &[(u8, &[u8])] = &[
    (0, &[0x2f, 0x0e]),
    (6, &[0x0f, 0x8b, 0x93, 0xc1]),
    (0xe7, &[0xc1]),
    (0x30, &[8]),
    (0x50, &[0x77]),
    (0x62, &[0x76, 0x76, 0x76, 0x5a, 0x9d, 0x8a, 0x76, 0x62]),
    (0x61, &[3, 0x20, 2, 0xa8]),
    (0xe0, &[0x10]),
    (0x65, &[0, 0, 0, 0]),
    (0xe9, &[1]),
];

pub struct Ssd2677 {
    sticky: bool,
    width_bytes: u16,
    height: u16,
    needs_power_on: bool,
    needs_initial_full: bool,
    latched_waveform: u8,
    absolute_gray: bool,
    reader: bool,
    after_reader: bool,
    dark: bool,
    glass_unknown: bool,
    gray_pending: bool,
    mask_ready: bool,
    image_retained: bool,
    old: Plane,
    lsb: Plane,
}
impl Ssd2677 {
    pub fn new(sticky: bool, width: u16, height: u16) -> Self {
        let size = usize::from(width / 8) * usize::from(height);
        Self {
            sticky,
            width_bytes: width / 8,
            height,
            needs_power_on: true,
            needs_initial_full: true,
            latched_waveform: 0,
            absolute_gray: false,
            reader: false,
            after_reader: false,
            dark: false,
            glass_unknown: false,
            gray_pending: false,
            mask_ready: false,
            image_retained: false,
            old: Plane::new(size),
            lsb: Plane::new(size),
        }
    }
    /// # Safety
    /// Use the same allocator that supplied every retained plane.
    pub unsafe fn release(&mut self, memory: &mut impl Psram) {
        self.old.release(memory);
        self.lsb.release(memory);
    }
    pub fn capabilities(&self, mode: u32) -> u32 {
        use crate::constants::*;
        match mode {
            0 => CAP_OVERLAY,
            1 => CAP_ABSOLUTE | CAP_COMBINED,
            _ => 0,
        }
    }
    fn wait(&self, bus: &mut impl Bus, tag: u32) {
        let polarity = if self.sticky {
            ACTIVE_LOW_READY
        } else {
            ACTIVE_LOW
        };
        bus.busy_wait(polarity, tag);
    }
    pub fn init(&mut self, bus: &mut impl Bus) {
        if self.sticky {
            bus.reset_level(0);
            bus.delay_ms(20);
            bus.reset_level(1);
            bus.delay_ms(10);
        } else {
            bus.reset(0);
        }
        self.wait(bus, TAG_RESET);
        for &(command, data) in if self.sticky { STICKY_INIT } else { PICCO_INIT } {
            bus.cmd(command);
            bus.data_span(data);
            if command == 0 && !self.sticky {
                bus.delay_ms(10);
            }
            if self.sticky && (command == 0 || command == 0xe9) {
                self.wait(bus, TAG_INIT);
            }
        }
        if !self.sticky {
            self.wait(bus, TAG_INIT);
        }
        self.needs_power_on = true;
        self.latched_waveform = 0;
        self.image_retained = false;
    }
    fn latch(&mut self, bus: &mut impl Bus, code: u8) {
        if self.latched_waveform != 0 && self.latched_waveform != code {
            self.init(bus);
        }
        bus.cmd(0xe0);
        bus.data8(0x12);
        bus.cmd(0xe6);
        bus.data8(code);
        bus.cmd(0xa5);
        self.wait(bus, TAG_LATCH);
        bus.delay_ms(10);
        self.latched_waveform = code;
    }
    pub fn begin(&mut self, bus: &mut impl Bus, memory: &mut impl Psram) {
        self.init(bus);
        self.init_history(memory);
    }
    pub fn init_history(&mut self, memory: &mut impl Psram) {
        self.needs_initial_full = true;
        self.glass_unknown = true;
        self.gray_pending = false;
        self.mask_ready = false;
        if self.old.ensure(memory) {
            self.old.bytes_mut().fill(255);
        }
    }
    fn packed(
        &self,
        bus: &mut impl Bus,
        hi: &[u8],
        lo: &[u8],
        exclusive: bool,
        overlay: Option<Overlay>,
        chunk: &mut [u8; 1024],
    ) {
        bus.cmd(0x10);
        bus.txn_begin();
        let mut n = 0;
        for row in 0..self.height {
            let offset = usize::from(if self.sticky {
                self.height - 1 - row
            } else {
                row
            }) * usize::from(self.width_bytes);
            for xb in 0..usize::from(self.width_bytes) {
                let i = offset + xb;
                let pixel = |plane: &[u8]| {
                    let value = plane.get(i).copied().unwrap_or(255);
                    overlay.map_or(value, |o| o.apply(i, usize::from(self.width_bytes), value))
                };
                let low = pixel(lo);
                let high = pixel(hi) & if exclusive { !low } else { 255 };
                const SPREAD: [u8; 16] =
                    [0, 1, 4, 5, 16, 17, 20, 21, 64, 65, 68, 69, 80, 81, 84, 85];
                let pack = |h: u8, l: u8| SPREAD[usize::from(h)] << 1 | SPREAD[usize::from(l)];
                chunk[n] = pack(high >> 4, low >> 4);
                chunk[n + 1] = pack(high & 15, low & 15);
                n += 2;
                if n == chunk.len() {
                    bus.txn_write(chunk);
                    n = 0;
                }
            }
        }
        if n != 0 {
            bus.txn_write(&chunk[..n]);
        }
        bus.txn_end();
    }
    fn power_on(&mut self, bus: &mut impl Bus) {
        if self.needs_power_on {
            bus.cmd(4);
            self.wait(bus, TAG_ON);
            self.needs_power_on = false;
        }
    }
    fn refresh(&mut self, bus: &mut impl Bus, off: bool) {
        self.power_on(bus);
        bus.cmd(0x12);
        bus.data8(0);
        bus.refresh_wait(TAG_REFRESH);
        if off {
            self.power_off(bus);
        }
    }
    fn power_off(&mut self, bus: &mut impl Bus) {
        if self.needs_power_on {
            return;
        }
        bus.cmd(2);
        bus.data8(0);
        self.wait(bus, TAG_OFF);
        self.needs_power_on = true;
    }
    pub fn power_off_between_frames(&mut self, bus: &mut impl Bus) {
        self.power_off(bus);
    }
    fn refresh_lut(&mut self, bus: &mut impl Bus, lut: &[u8; 535], off: bool) {
        bus.cmd(0x20);
        bus.data_span(lut);
        self.refresh(bus, off);
    }
    pub fn display(
        &mut self,
        bus: &mut impl Bus,
        fb: &[u8],
        mut mode: u32,
        off: bool,
        chunk: &mut [u8; 1024],
    ) {
        self.image_retained = false;
        if self.gray_pending {
            correct_old(self.old.bytes_mut(), self.lsb.bytes(), fb);
            self.gray_pending = false;
        }
        if self.needs_initial_full {
            mode = 0;
        }
        if self.sticky {
            let fast = mode == 2 && self.old.allocated();
            self.latch(bus, if fast { 0x19 } else { 0xee });
            self.packed(
                bus,
                if fast { self.old.bytes() } else { fb },
                fb,
                false,
                None,
                chunk,
            );
            self.refresh(bus, !fast || off);
        } else {
            if !self.old.allocated() {
                mode = 0;
            }
            let reading = self.reader || self.after_reader;
            self.after_reader = self.reader;
            if self.glass_unknown && self.old.allocated() {
                self.old.bytes_mut().fill(0);
                self.packed(bus, self.old.bytes(), &[], false, None, chunk);
                self.refresh_lut(bus, &lut::FULL, true);
                self.old.bytes_mut().fill(255);
            }
            self.glass_unknown = false;
            let redraw = reading
                || (mode == 2
                    && self
                        .old
                        .bytes()
                        .iter()
                        .zip(fb)
                        .filter(|(a, b)| a != b)
                        .count()
                        > fb.len() / 8);
            if mode == 2 && (self.dark || (redraw && !reading)) {
                for (old, new) in self.old.bytes_mut().iter_mut().zip(fb) {
                    if self.dark || *old != *new {
                        *old |= !new;
                    }
                }
            }
            self.packed(bus, self.old.bytes(), fb, false, None, chunk);
            let waveform = match (mode, redraw) {
                (2, true) => &lut::FAST,
                (2, false) => &lut::MODE3,
                _ => &lut::FULL,
            };
            self.refresh_lut(bus, waveform, mode != 2 || redraw);
        }
        if self.old.allocated() {
            self.old.bytes_mut().copy_from_slice(fb);
        }
        self.needs_initial_full = false;
    }
    pub fn reader(&mut self, reading: bool) {
        self.reader = reading;
    }
    pub fn background(&mut self, dark: bool) {
        self.dark = dark;
    }
    pub fn resync(&mut self) {
        self.absolute_gray = false;
        self.gray_pending = false;
        if !self.sticky {
            self.needs_initial_full = true;
        }
    }
    pub fn begin_text(
        &mut self,
        bus: &mut impl Bus,
        fb: &[u8],
        fallback: u32,
        chunk: &mut [u8; 1024],
    ) -> bool {
        self.image_retained = false;
        self.absolute_gray = false;
        let clean = fallback != 2 || self.needs_initial_full;
        if clean {
            self.display(bus, fb, fallback, false, chunk);
        }
        clean
    }
    pub fn text_failed(&mut self) {
        self.needs_initial_full = true;
    }
    pub fn gray_pending(&self) -> bool {
        self.gray_pending
    }
    pub fn text(
        &mut self,
        bus: &mut impl Bus,
        text: &mut impl crate::ssd::Text,
        memory: &mut impl Psram,
        chunk: &mut [u8; 1024],
    ) {
        if !self.sticky {
            self.power_on(bus);
        } else if !matches!(self.latched_waveform, 0 | 0xff) {
            self.init(bus);
        }
        self.packed(bus, text.high(), text.low(), false, None, chunk);
        self.refresh_lut(bus, &lut::TEXT, true);
        if self.sticky {
            self.latched_waveform = 0xff;
        }
        text.finish([1, 2, 3, 4].map(text_dose));
        if self.old.allocated() {
            self.old.bytes_mut().copy_from_slice(text.base());
        }
        if self.old.allocated() && self.lsb.ensure(memory) {
            text.mask(self.lsb.bytes_mut());
            self.gray_pending = true;
        } else {
            self.needs_initial_full = true;
        }
        self.mask_ready = false;
        self.after_reader = true;
    }
    #[allow(clippy::too_many_arguments)]
    pub fn gray_begin(
        &mut self,
        bus: &mut impl Bus,
        fb: &[u8],
        mode: u32,
        fallback: u32,
        off: bool,
        chunk: &mut [u8; 1024],
        memory: &mut impl Psram,
    ) {
        self.image_retained = false;
        self.absolute_gray = mode == 1;
        if self.absolute_gray {
            self.gray_pending = false;
            if (!self.sticky && !self.old.allocated()) || !self.lsb.ensure(memory) {
                self.display(bus, fb, 0, true, chunk);
            }
            return;
        }
        if self.sticky && mode == 0 && fallback == 2 && !self.needs_initial_full {
            for (old, new) in self.old.bytes_mut().iter_mut().zip(fb) {
                *old |= !new;
            }
        }
        self.display(bus, fb, fallback, off, chunk);
    }
    pub fn gray_lsb(&mut self, data: &[u8], memory: &mut impl Psram) {
        self.image_retained = false;
        self.mask_ready = false;
        if self.lsb.allocated() || (!self.absolute_gray && self.lsb.ensure(memory)) {
            self.lsb.bytes_mut().copy_from_slice(data);
        }
    }
    pub fn gray_msb(&mut self, bus: &mut impl Bus, data: &[u8], chunk: &mut [u8; 1024]) {
        if !self.lsb.allocated() {
            return;
        }
        if self.absolute_gray {
            if self.sticky {
                self.latch(bus, 0xfa);
                self.packed(bus, data, self.lsb.bytes(), false, None, chunk);
            } else if self.old.allocated() {
                self.old.bytes_mut().copy_from_slice(data);
                self.needs_initial_full = true;
            }
            return;
        }
        if self.sticky {
            self.init(bus);
        } else {
            self.power_on(bus);
        }
        self.packed(bus, data, self.lsb.bytes(), true, None, chunk);
        if !self.sticky {
            self.lsb.bytes_mut().copy_from_slice(data);
            self.mask_ready = true;
        }
    }
    pub fn gray_display(
        &mut self,
        bus: &mut impl Bus,
        fb: &[u8],
        off: bool,
        chunk: &mut [u8; 1024],
    ) {
        if self.absolute_gray {
            self.absolute_gray = false;
            if !self.lsb.allocated() || (!self.sticky && !self.old.allocated()) {
                return;
            }
            if self.sticky {
                self.refresh(bus, true);
            } else {
                self.power_on(bus);
                self.packed(bus, self.old.bytes(), self.lsb.bytes(), false, None, chunk);
                self.refresh_lut(bus, &lut::IMAGE, off);
                self.image_retained = true;
            }
            self.needs_initial_full = true;
        } else if self.sticky {
            if !self.lsb.allocated() {
                return;
            }
            self.refresh_lut(bus, &lut::GRAY, off);
            self.latched_waveform = 0xff;
        } else if !self.lsb.allocated() {
            if !self.dark {
                self.display(bus, fb, 0, off, chunk);
            }
        } else {
            self.refresh_lut(bus, &lut::GRAY, true);
            self.gray_pending = self.mask_ready;
            self.mask_ready = false;
        }
    }
    pub fn overlay(
        &mut self,
        bus: &mut impl Bus,
        overlay: Overlay,
        chunk: &mut [u8; 1024],
    ) -> bool {
        if !self.image_retained || !overlay.valid(self.width_bytes * 8, self.height) {
            return false;
        }
        self.power_on(bus);
        self.packed(
            bus,
            self.old.bytes(),
            self.lsb.bytes(),
            false,
            Some(overlay),
            chunk,
        );
        self.refresh_lut(bus, &lut::IMAGE, true);
        true
    }
    pub fn sleep(&mut self, bus: &mut impl Bus) {
        self.power_off(bus);
        bus.cmd(7);
        bus.data8(0xa5);
        self.needs_initial_full = true;
        self.image_retained = false;
    }
}

fn text_dose(table: usize) -> i32 {
    fn count(v: u8) -> i32 {
        [4, 7, 6, 1, 0, 3]
            .into_iter()
            .enumerate()
            .map(|(i, b)| i32::from((!v >> b) & 1) << i)
            .sum()
    }
    let start = 7 + table * 88;
    let mut dose = 0;
    for g in lut::TEXT[start..start + 88].chunks_exact(11) {
        for phase in [0, 1, 2, 4, 5, 6] {
            let levels = g[1 + phase / 4];
            let frames = count(g[3 + phase]) * count(g[0]);
            if levels & (1 << [2, 0, 6][phase % 4]) == 0 {
                dose += frames;
            }
            if levels & (1 << [5, 3, 1][phase % 4]) == 0 {
                dose -= frames;
            }
        }
    }
    dose
}
