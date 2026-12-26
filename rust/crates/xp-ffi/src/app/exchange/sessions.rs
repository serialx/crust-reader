use super::{
    session_log::*, with_file, Account, Ptr, Request, Slot, Span, Text, Vec, CAPACITY, IO,
};
use crate::hal::{clock, time};
use core::{fmt::Write, mem::MaybeUninit};

const BATCH: usize = 20;
const STATE: &core::ffi::CStr = c"/.crosspoint/reading_sessions_sync.json";

pub(super) fn trusted() -> i64 {
    unsafe { time::xp_hal_time_now((IO.time)()) }
}
pub(super) fn chip() -> Option<i64> {
    let mut services = MaybeUninit::uninit();
    let mut utc = 0;
    // Same cached RTC sample, including the freshness guard in HalClock::utcNow.
    unsafe {
        let state = (IO.clock)(services.as_mut_ptr());
        if !clock::xp_hal_clock_read(state, services.as_ptr(), &mut utc) {
            return None;
        }
        let age = (IO.age)();
        if age >= 30_000 {
            return None;
        }
        utc += i64::from(age / 1000);
    }
    (1_735_689_600..4_102_444_800).contains(&utc).then_some(utc)
}
fn line(file: Ptr, offset: &mut usize, buf: &mut [u8]) -> Option<(usize, Line)> {
    let mut next = *offset;
    loop {
        let n = unsafe { (IO.read_at)(file, next, buf.as_mut_ptr(), 512) };
        if n <= 0 {
            return None;
        }
        let bytes = &buf[..n as usize];
        if let Some(end) = bytes.iter().position(|&b| b == b'\n') {
            let start = *offset;
            let overlong = next != *offset;
            *offset = next + end + 1;
            if overlong {
                next = *offset;
                continue;
            }
            let row = bytes[..end].split(|b| *b == 0).next()?;
            let mut entry = Line {
                start: 0,
                seconds: 0,
                zone: 0,
                document: [0; 33],
                chip: false,
            };
            if unsafe { xp_session_read(Text::from_bytes(row), &mut entry) } {
                return Some((start, entry));
            }
            next = *offset;
        } else if n < 512 {
            return None;
        } else {
            next += 512;
        }
    }
}
fn id<'a>(buf: &'a mut [u8; 40], start: i64, mac: &[u8; 6]) -> Option<&'a [u8]> {
    let mut out = Output {
        bytes: buf,
        used: 0,
    };
    write!(out, "{start}-").ok()?;
    let hex = b"0123456789abcdef";
    for b in mac {
        out.put(&[hex[(b >> 4) as usize], hex[(b & 15) as usize]])
            .ok()?;
    }
    let used = out.used;
    Some(&buf[..used])
}
impl Request<'_> {
    pub(super) fn sessions(&mut self) -> Option<()> {
        let log = c"/.crosspoint/reading_sessions.jsonl";
        let mut slot = Slot::<12>::new();
        let file = slot.ptr();
        // The handle stays open across all batches and cursor writes.
        unsafe {
            if !(IO.exists)(log.as_ptr()) {
                return Some(());
            }
            if !(IO.open)(file, log.as_ptr()) {
                return None;
            }
            let result = self.upload(file);
            (IO.close)(file);
            result
        }
    }
    #[inline(never)]
    fn upload(&mut self, file: Ptr) -> Option<()> {
        let key = Account::load().build(true, b"", b"")?;
        let account = Text::from_bytes(&key);
        let mut offset = 0;
        let mut mac = [0; 6];
        unsafe {
            if (IO.exists)(STATE.as_ptr()) {
                with_file(c"RSL", STATE.as_ptr(), CAPACITY, |state| {
                    xp_session_offset(Text::from_bytes(state), account, &mut offset).then_some(())
                })?;
            }
            if offset > (IO.size)(file) {
                offset = 0;
            }
            (IO.mac)(mac.as_mut_ptr());
        }
        let rtc = chip();
        let clock = rtc.unwrap_or_else(trusted);
        let now = trusted().max(clock);
        let url = Account::load().build(false, b"/api/v1/stats/sessions", b"")?;
        let mut buf = Vec::new();
        buf.try_reserve_exact(513).ok()?;
        buf.resize(513, 0);
        let mut consumed = offset;
        let mut id_buf = [0; 40];
        for _ in 0..10 {
            let mut out = Output {
                bytes: &mut self.buffer,
                used: 0,
            };
            out.put(br#"{"device_id":"crosspoint-reader","items":["#)
                .ok()?;
            let mut starts = [0; BATCH];
            let mut count = 0;
            let mut chip_batch = false;
            let mut end = false;
            while count < BATCH {
                let Some((start_offset, entry)) = line(file, &mut consumed, &mut buf) else {
                    end = true;
                    break;
                };
                let Line {
                    start,
                    seconds,
                    zone,
                    document,
                    chip,
                } = entry;
                let until = start + i64::from(seconds);
                let future = now > 0 && until > now + 300;
                if chip && rtc.is_none() && future {
                    // Retry the row when the chip that stamped it becomes readable.
                    consumed = start_offset;
                    end = true;
                    break;
                }
                if start < 946684800
                    || !(10..=604800).contains(&seconds)
                    || future
                    || starts[..count].contains(&start)
                {
                    continue;
                }
                if count > 0 && chip != chip_batch {
                    consumed = start_offset;
                    break;
                }
                chip_batch = chip;
                if count > 0 {
                    out.put(b",").ok()?;
                }
                out.put(br#"{"session_id":""#).ok()?;
                out.put(id(&mut id_buf, start, &mac)?).ok()?;
                out.put(br#"","document":""#).ok()?;
                out.put(&document[..32]).ok()?;
                let zone = zone.clamp(-720, 840);
                write!(
                    out,
                    "\",\"started_at\":{start},\"ended_at\":{until},\
                     \"seconds\":{seconds},\"utc_offset_minutes\":{zone}}}"
                )
                .ok()?;
                starts[count] = start;
                count += 1;
            }
            if count > 0 {
                let device = if chip_batch {
                    chip().unwrap_or(0)
                } else {
                    trusted()
                };
                out.put(b"]").ok()?;
                if device > 0 {
                    write!(out, ",\"device_time\":{device}").ok()?;
                }
                out.put(b"}").ok()?;
                let used = out.used;
                let n = self.transfer(&url, used);
                let response = Text::from_bytes(&self.buffer[..n]);
                for &start in &starts[..count] {
                    if !unsafe {
                        xp_session_ack(response, Text::from_bytes(id(&mut id_buf, start, &mac)?))
                    } {
                        return None;
                    }
                }
            }
            if consumed != offset {
                offset = consumed;
                unsafe {
                    let n = xp_session_cursor(self.buffer.as_mut_ptr(), CAPACITY, account, offset);
                    if n == 0 || !(IO.save)(STATE.as_ptr(), Span::new(&self.buffer[..n])) {
                        return None;
                    }
                }
            }
            if end {
                break;
            }
        }
        Some(())
    }
}
