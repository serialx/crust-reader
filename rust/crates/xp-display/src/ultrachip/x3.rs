#![forbid(unsafe_code)]
use super::tags::*;
use super::{fill, flipped, wait_start, x3_luts::*};
use crate::{constants::*, frame::Source, Bus};

// Tags 30..40 preserve the SDK's UC8279-X3 wait messages.
const PON: u32 = TAG_UC8279_X3_PON;
const POF: u32 = TAG_UC8279_X3_POF;
const DRF: u32 = TAG_UC8279_X3_DRF;
const GRAY_PON: u32 = TAG_UC8279_X3_GRAY_PON;
const GRAY_DRF: u32 = TAG_UC8279_X3_GRAY_DRF;
const DIRECT_DRF: u32 = TAG_UC8279_X3_DIRECT_GRAY_DRF;
const GRAY_POF: u32 = TAG_UC8279_X3_GRAY_POF;
const POWER_DOWN: u32 = TAG_UC8279_X3_POWER_DOWN;

const STATE_SCREEN_ON: u16 = 1 << 0;
const STATE_FIRST: u16 = 1 << 1;
const STATE_OLD_VALID: u16 = 1 << 2;
const STATE_FORCE_FULL: u16 = 1 << 3;
const STATE_IN_GRAY: u16 = 1 << 4;
const STATE_LSB_VALID: u16 = 1 << 5;
const STATE_DIRECT_PASS: u16 = 1 << 6;
const STATE_DIRECT_ON_PANEL: u16 = 1 << 7;
const STATE_PENDING: u16 = 1 << 8;
const STATE_PENDING_OFF: u16 = 1 << 9;
const STATE_PENDING_GC: u16 = 1 << 10;
const STATE_FINISHED_SOURCE: u16 = 1 << 11;
const STATE_RESTORE_WINDOW: u16 = 1 << 12;

pub struct Uc8279X3 {
    generation: u32,
    pending_columns: Option<(u8, u8)>,
    width: u16,
    height: u16,
    initial_fulls: u8,
    state_flags: u16,
}

impl Uc8279X3 {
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

    pub const fn new(width: u16, height: u16) -> Self {
        Self {
            generation: 0,
            pending_columns: None,
            state_flags: STATE_FIRST,
            width,
            height,
            initial_fulls: 0,
        }
    }
    pub fn capabilities(&self, mode: u32) -> u32 {
        CAP_ASYNC_DISPLAY
            | match mode {
                0 => CAP_OVERLAY | CAP_STRIPS,
                1 => CAP_ABSOLUTE | CAP_STRIPS,
                2 => CAP_ABSOLUTE | CAP_STRIPS | CAP_COMBINED,
                _ => 0,
            }
    }
    fn wait(bus: &mut impl Bus, tag: u32) {
        bus.busy_wait(2, tag);
    }
    fn window(bus: &mut impl Bus) {
        bus.cmd(0x91);
        bus.cmd_data(0x90, &[0, 0, 3, 0x17, 0, 0, 2, 0x0f, 1]);
    }
    fn bank(bus: &mut impl Bus, bank: &[[u8; 43]; 5]) {
        for row in bank {
            bus.cmd(row[0]);
            bus.data_span(&row[1..]);
        }
    }
    fn plane(&self, bus: &mut impl Bus, cmd: u8, source: &mut dyn Source) -> Result<(), u32> {
        crate::frame::x3_resident_plane(bus, cmd, source, |bus, band| bus.reverse_band(band))?;
        bus.cmd(0x11);
        Ok(())
    }
    fn upload_bw(
        &mut self,
        bus: &mut impl Bus,
        cmd: u8,
        source: &mut dyn Source,
        columns: Option<(u8, u8)>,
    ) -> Result<(), u32> {
        let Some((first, end)) = columns else {
            return self.plane(bus, cmd, source);
        };
        let xs = (u16::from(first) * 8).to_be_bytes();
        let xe = (u16::from(end) * 8 - 1).to_be_bytes();
        bus.cmd_data(0x90, &[xs[0], xs[1], xe[0], xe[1], 0, 0, 2, 0x0f, 1]);
        let result = crate::frame::x3_resident_plane(bus, cmd, source, |bus, band| {
            bus.reverse_columns(band, first, end)
        });
        // Data Stop belongs inside partial mode, before restoring the full scan.
        bus.cmd(0x11);
        self.set(STATE_RESTORE_WINDOW, true);
        self.restore_window(bus)?;
        result
    }
    fn restore_window(&mut self, bus: &mut impl Bus) -> Result<(), u32> {
        // On timeout the next operation must still restore the full address range.
        Self::ready(bus)?;
        bus.cmd_data(0x90, &[0, 0, 3, 0x17, 0, 0, 2, 0x0f, 1]);
        Self::ready(bus)?;
        self.set(STATE_RESTORE_WINDOW, false);
        Ok(())
    }
    fn cdi(&self, bus: &mut impl Bus) {
        bus.cmd(0x50);
        bus.data8(if self.has(STATE_FIRST) { 0x97 } else { 0xd7 });
    }
    pub fn begin(&mut self, bus: &mut impl Bus) {
        self.set(STATE_DIRECT_ON_PANEL, false);
        self.set(STATE_DIRECT_PASS, false);
        bus.reset(50);
        self.set(STATE_FORCE_FULL, false);
        let mut i = 0;
        while i < INIT.len() {
            let cmd = INIT[i];
            let n = INIT[i + 1] as usize;
            i += 2;
            bus.cmd(cmd);
            for value in &INIT[i..i + n] {
                bus.data8(*value);
            }
            i += n;
        }
        self.set(STATE_SCREEN_ON, false);
        self.set(STATE_FIRST, true);
        self.set(STATE_OLD_VALID, false);
        self.initial_fulls = 2;
    }
    pub fn display(
        &mut self,
        bus: &mut impl Bus,
        data: &mut dyn Source,
        mode: u32,
        off: bool,
    ) -> Result<(), u32> {
        self.start_bw(bus, data, mode, off, None)?;
        self.finish_bw(bus, data, None)
    }
    fn ready(bus: &mut impl Bus) -> Result<(), u32> {
        if bus.busy_level() == 0 {
            bus.refresh_wait(DRF);
            if bus.busy_level() == 0 {
                return Err(INVALID);
            }
        }
        Ok(())
    }
    pub fn interrupt(&mut self, bus: &mut impl Bus, operation: u32) -> Result<(), u32> {
        self.set(STATE_FINISHED_SOURCE, false);
        if operation != OP_QUERY || self.has(STATE_PENDING) {
            self.generation = 0;
            self.pending_columns = None;
        }
        if operation == OP_BEGIN {
            self.set(STATE_RESTORE_WINDOW, false);
        } else if operation != OP_QUERY && self.has(STATE_RESTORE_WINDOW) {
            self.restore_window(bus)?;
        } else if self.has(STATE_PENDING) && !matches!(operation, OP_DISPLAY_FINISH | OP_QUERY) {
            Self::ready(bus)?;
        }
        Ok(())
    }
    pub fn update_source(
        &mut self,
        bus: &mut impl Bus,
        data: &mut dyn Source,
        operation: u32,
        mode: u32,
        update: crate::HomeUpdate,
    ) -> Result<u32, u32> {
        // A generation is provisional between START and a matching FINISH.
        let generation = core::mem::take(&mut self.generation);
        let pending = self.pending_columns.take();
        let finished = self.has(STATE_FINISHED_SOURCE);
        self.set(STATE_FINISHED_SOURCE, false);
        if self.has(STATE_RESTORE_WINDOW) {
            self.restore_window(bus)?;
        }
        let matched = generation != 0 && generation == update.current;
        match operation {
            OP_DISPLAY | OP_DISPLAY_START => {
                let columns = if bus.busy_level() == 0 {
                    Self::ready(bus)?;
                    None
                } else if self.has(STATE_OLD_VALID)
                    && !self
                        .has(STATE_FIRST | STATE_FORCE_FULL | STATE_DIRECT_ON_PANEL | STATE_PENDING)
                {
                    update.columns(generation)
                } else {
                    None
                };
                self.start_bw(bus, data, mode, false, columns)?;
                if operation == OP_DISPLAY_START {
                    self.pending_columns = columns;
                    self.generation = update.current;
                    return Ok(RESULT_COMMITTED | RESULT_ASYNC);
                }
                self.finish_bw(bus, data, columns)?;
                self.generation = update.current;
            }
            OP_DISPLAY_FINISH => {
                if self.has(STATE_PENDING) {
                    self.finish_bw(bus, data, if matched { pending } else { None })?;
                    if matched {
                        self.generation = generation;
                        self.set(STATE_FINISHED_SOURCE, true);
                    }
                }
            }
            OP_GRAY_CLEANUP => {
                Self::ready(bus)?;
                self.cleanup(bus, Some(data))?;
                if finished && matched {
                    self.generation = generation;
                }
            }
            _ => return Err(UNSUPPORTED),
        }
        Ok(RESULT_COMMITTED)
    }
    pub fn start(
        &mut self,
        bus: &mut impl Bus,
        data: &mut dyn Source,
        mode: u32,
        off: bool,
    ) -> Result<(), u32> {
        self.start_bw(bus, data, mode, off, None)
    }
    fn start_bw(
        &mut self,
        bus: &mut impl Bus,
        data: &mut dyn Source,
        mode: u32,
        off: bool,
        columns: Option<(u8, u8)>,
    ) -> Result<(), u32> {
        let unknown_old = self.has(STATE_DIRECT_ON_PANEL) || !self.has(STATE_OLD_VALID);
        self.set(STATE_DIRECT_ON_PANEL, false);
        self.set(STATE_DIRECT_PASS, false);
        let gc = mode != 2 || unknown_old || self.has(STATE_FORCE_FULL) || self.initial_fulls > 0;
        if unknown_old {
            // Matching OLD and NEW select the balanced WW and BB rows of GC.
            Self::window(bus);
            self.plane(bus, 0x10, data)?;
        } else {
            bus.cmd(0x91);
        }
        self.upload_bw(bus, 0x13, data, columns)?;
        self.cdi(bus);
        Self::bank(bus, if gc { &BW_GC } else { &BW_DU });
        self.set(STATE_PENDING_GC, gc);
        self.power_on(bus, PON);
        bus.cmd(0x12);
        wait_start(bus);
        self.set(STATE_PENDING_OFF, off);
        self.set(STATE_PENDING, true);
        Ok(())
    }
    fn power_on(&mut self, bus: &mut impl Bus, tag: u32) {
        if !self.has(STATE_SCREEN_ON) {
            bus.cmd(4);
            Self::wait(bus, tag);
            self.set(STATE_SCREEN_ON, true);
        }
    }
    fn power_off(&mut self, bus: &mut impl Bus, tag: u32) {
        bus.cmd(2);
        Self::wait(bus, tag);
        self.set(STATE_SCREEN_ON, false);
    }
    pub fn finish(&mut self, bus: &mut impl Bus, data: &mut dyn Source) -> Result<(), u32> {
        self.finish_bw(bus, data, None)
    }
    fn finish_bw(
        &mut self,
        bus: &mut impl Bus,
        data: &mut dyn Source,
        columns: Option<(u8, u8)>,
    ) -> Result<(), u32> {
        if !self.has(STATE_PENDING) {
            return Ok(());
        }
        self.set(STATE_PENDING, false);
        bus.refresh_wait(DRF);
        if bus.busy_level() == 0 {
            return Err(INVALID);
        }
        bus.cmd(0x50);
        bus.data8(0xd7);
        self.upload_bw(bus, 0x10, data, columns)?;
        bus.cmd(0x92);
        if columns.is_some() {
            Self::ready(bus)?;
        }
        self.set(STATE_OLD_VALID, true);
        self.set(STATE_FIRST, false);
        self.set(STATE_FORCE_FULL, false);
        if self.has(STATE_PENDING_GC) && self.initial_fulls > 0 {
            self.initial_fulls -= 1;
        }
        if self.has(STATE_PENDING_OFF) {
            self.power_off(bus, POF);
        }
        Ok(())
    }
    pub fn resync(&mut self) {
        self.set(STATE_DIRECT_PASS, false);
        self.set(STATE_LSB_VALID, false);
        self.set(STATE_FORCE_FULL, true);
    }
    pub fn skip_initial(&mut self) {
        self.set(STATE_OLD_VALID, true);
        self.initial_fulls = 0;
    }
    pub fn sleep(&mut self, bus: &mut impl Bus) {
        self.set(STATE_DIRECT_ON_PANEL, false);
        self.set(STATE_DIRECT_PASS, false);
        self.set(STATE_LSB_VALID, false);
        if self.has(STATE_SCREEN_ON) {
            self.power_off(bus, POWER_DOWN);
        }
        bus.cmd(7);
        bus.data8(0xa5);
    }
    fn gray_refresh(&mut self, bus: &mut impl Bus, off: bool) {
        self.power_on(bus, GRAY_PON);
        bus.cmd(0x12);
        Self::wait(
            bus,
            if self.has(STATE_DIRECT_PASS) {
                DIRECT_DRF
            } else {
                GRAY_DRF
            },
        );
        if off {
            self.power_off(bus, GRAY_POF);
        }
    }
    pub fn lsb(&mut self, bus: &mut impl Bus, data: Option<&mut dyn Source>) -> Result<(), u32> {
        self.set(STATE_LSB_VALID, false);
        let Some(data) = data else {
            return Ok(());
        };
        Self::window(bus);
        self.plane(bus, 0x10, data)?;
        bus.cmd(0x92);
        self.set(STATE_LSB_VALID, true);
        Ok(())
    }
    pub fn msb(&mut self, bus: &mut impl Bus, data: Option<&mut dyn Source>) -> Result<(), u32> {
        let Some(data) = data else {
            return Ok(());
        };
        if !self.has(STATE_LSB_VALID) {
            return Ok(());
        }
        Self::window(bus);
        self.plane(bus, 0x13, data)?;
        bus.cmd(0x92);
        Ok(())
    }
    pub fn strip(
        &mut self,
        bus: &mut impl Bus,
        data: Option<&[u8]>,
        plane: u32,
        y: u16,
        rows: u16,
    ) -> Result<(), u32> {
        let Some(data) = data else {
            return Ok(());
        };
        if rows == 0 || y >= self.height || rows > self.height - y {
            return Ok(());
        }
        let end = self.width - 1;
        let ys = self.height - y - rows;
        let ye = self.height - 1 - y;
        bus.cmd(0x91);
        bus.cmd_data(
            0x90,
            &[
                0,
                0,
                (end >> 8) as u8,
                end as u8,
                (ys >> 8) as u8,
                ys as u8,
                (ye >> 8) as u8,
                ye as u8,
                1,
            ],
        );
        let result = flipped(
            bus,
            if plane == 0 { 0x10 } else { 0x13 },
            data,
            self.width / 8,
        );
        bus.cmd(0x92);
        result?;
        if plane == 0 {
            self.set(STATE_LSB_VALID, true);
        }
        Ok(())
    }
    pub fn gray(&mut self, bus: &mut impl Bus, off: bool, factory: bool) {
        if !self.has(STATE_LSB_VALID) {
            return;
        }
        let absolute = factory || self.has(STATE_DIRECT_PASS);
        self.set(STATE_IN_GRAY, !absolute);
        Self::window(bus);
        let regs = if absolute {
            [0x20, 0x24, 0x22, 0x23, 0x21]
        } else {
            [0x20, 0x23, 0x22, 0x21, 0x24]
        };
        for (reg, row) in regs.iter().zip(if absolute { &XTH4 } else { &XTF_AA }) {
            bus.cmd(*reg);
            bus.data_span(row);
        }
        self.cdi(bus);
        self.gray_refresh(bus, off);
        bus.cmd(0x92);
        self.set(STATE_FIRST, false);
        self.set(STATE_OLD_VALID, false);
        self.set(STATE_DIRECT_ON_PANEL, self.has(STATE_DIRECT_PASS));
        self.set(STATE_FORCE_FULL, absolute);
        self.set(STATE_LSB_VALID, false);
        if self.has(STATE_DIRECT_PASS) {
            self.initial_fulls = 0;
        }
        self.set(STATE_DIRECT_PASS, false);
    }
    pub fn gray_begin(
        &mut self,
        bus: &mut impl Bus,
        data: Option<&mut dyn Source>,
        mode: u32,
        fallback: u32,
        off: bool,
    ) -> Result<(), u32> {
        self.set(STATE_DIRECT_PASS, mode == 2);
        if self.has(STATE_DIRECT_PASS) {
            self.set(STATE_LSB_VALID, false);
            self.set(STATE_OLD_VALID, false);
            self.set(STATE_IN_GRAY, false);
            self.set(STATE_FORCE_FULL, true);
            return Ok(());
        }
        self.gray_base(bus, data.ok_or(INVALID)?, fallback, off)?;
        Ok(())
    }
    fn pre_lut(bus: &mut impl Bus) {
        bus.cmd(0xe0);
        bus.data8(2);
        bus.cmd(0xe5);
        bus.data8(0x5a);
        Self::bank(bus, &XTF_PRE_BW_MID);
    }
    pub fn gray_base<B: Bus>(
        &mut self,
        bus: &mut B,
        data: &mut dyn Source,
        fallback: u32,
        off: bool,
    ) -> Result<(), u32> {
        if self.has(STATE_IN_GRAY) {
            self.revert(bus);
        }
        let clean = !self.has(STATE_OLD_VALID)
            || self.has(STATE_LSB_VALID)
            || self.has(STATE_FORCE_FULL)
            || self.initial_fulls > 0;
        if clean {
            self.display(bus, data, fallback, false)?;
        }
        Self::window(bus);
        let mut refresh = |bus: &mut B| {
            bus.cmd(0x50);
            bus.data8(0xd7);
            Self::pre_lut(bus);
            self.gray_refresh(bus, off);
        };
        if clean {
            refresh(bus);
        } else {
            write_bw_planes(bus, data, refresh)?;
        }
        bus.cmd(0x92);
        if !clean {
            self.set(STATE_OLD_VALID, true);
        }
        Ok(())
    }
    pub fn precondition(&mut self, bus: &mut impl Bus, x: u16, y: u16, w: u16, h: u16) {
        if w == 0
            || h == 0
            || x >= self.width
            || y >= self.height
            || self.has(STATE_IN_GRAY)
            || !self.has(STATE_OLD_VALID)
            || self.has(STATE_LSB_VALID)
        {
            return;
        }
        let xe = ((x as u32 + w as u32 - 1).min(self.width as u32 - 1) as u16) | 7;
        let yend = (y as u32 + h as u32 - 1).min(self.height as u32 - 1) as u16;
        let xs = x & !7;
        let ys = self.height - 1 - yend;
        let ye = self.height - 1 - y;
        bus.cmd(0x91);
        bus.cmd_data(
            0x90,
            &[
                (xs >> 8) as u8,
                xs as u8,
                (xe >> 8) as u8,
                xe as u8,
                (ys >> 8) as u8,
                ys as u8,
                (ye >> 8) as u8,
                ye as u8,
                1,
            ],
        );
        self.cdi(bus);
        Self::pre_lut(bus);
        self.gray_refresh(bus, false);
        bus.cmd(0x92);
    }
    pub fn cleanup(
        &mut self,
        bus: &mut impl Bus,
        data: Option<&mut dyn Source>,
    ) -> Result<(), u32> {
        self.set(STATE_DIRECT_PASS, false);
        let Some(data) = data else {
            self.set(STATE_LSB_VALID, false);
            self.set(STATE_OLD_VALID, false);
            self.set(STATE_FORCE_FULL, true);
            return Ok(());
        };
        Self::window(bus);
        write_bw_planes(bus, data, |_| {})?;
        bus.cmd(0x92);
        self.set(STATE_LSB_VALID, false);
        self.set(STATE_OLD_VALID, true);
        self.set(STATE_IN_GRAY, false);
        Ok(())
    }
    pub fn revert(&mut self, bus: &mut impl Bus) {
        if !self.has(STATE_IN_GRAY) {
            return;
        }
        self.set(STATE_IN_GRAY, false);
        Self::window(bus);
        for cmd in [0x10, 0x13] {
            fill(bus, cmd, self.height, self.width / 8);
            bus.cmd(0x11);
        }
        bus.cmd(0x50);
        bus.data8(0xd7);
        Self::bank(bus, &BW_GC);
        self.gray_refresh(bus, false);
        bus.cmd(0x92);
        self.set(STATE_OLD_VALID, true);
        self.set(STATE_LSB_VALID, false);
    }
}

fn write_bw_planes<B: Bus>(
    bus: &mut B,
    source: &mut dyn Source,
    mut between: impl FnMut(&mut B),
) -> Result<(), u32> {
    crate::frame::x3_resident_planes(
        bus,
        &[0x13, 0x10],
        source,
        |bus, data| bus.reverse_band(data),
        |bus| {
            bus.cmd(0x11);
            between(bus);
        },
    )?;
    bus.cmd(0x11);
    Ok(())
}
