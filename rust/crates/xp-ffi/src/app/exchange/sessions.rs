#![forbid(unsafe_code)]
use super::{
    native::{self, chip, trusted, LogFile},
    session_log::*,
    with_file, Account, Request, Slot, Vec, CAPACITY,
};
use core::fmt::Write;
const BATCH: usize = 20;
const STATE: &core::ffi::CStr = c"/.crosspoint/reading_sessions_sync.json";

fn line(file: &mut LogFile<'_>, offset: &mut usize, buf: &mut [u8]) -> Option<(usize, Line)> {
    let mut next = *offset;
    loop {
        let bytes = file.read_at(next, buf.get_mut(..512)?)?;
        if let Some(end) = bytes.iter().position(|&b| b == b'\n') {
            let start = *offset;
            let overlong = next != *offset;
            *offset = next.checked_add(end)?.checked_add(1)?;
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
            if read_line(row, &mut entry) {
                return Some((start, entry));
            }
            next = *offset;
        } else if bytes.len() < 512 {
            return None;
        } else {
            next = next.checked_add(512)?;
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
impl Request {
    pub(super) fn sessions(&mut self) -> Option<()> {
        let log = c"/.crosspoint/reading_sessions.jsonl";
        let mut slot = Slot::<12>::new();
        if !native::exists(log) {
            return Some(());
        }
        let mut file = LogFile::open(&mut slot, log)?;
        self.upload(&mut file)
    }
    #[inline(never)]
    fn upload(&mut self, file: &mut LogFile<'_>) -> Option<()> {
        let key = Account::load().build(true, b"", b"")?;
        let account = key.as_slice();
        let mut offset = 0;
        if native::exists(STATE) {
            with_file(c"RSL", STATE, CAPACITY, |state| {
                read_offset(state, account, &mut offset).then_some(())
            })?;
        }
        if offset > file.size() {
            offset = 0;
        }
        let mac = native::mac();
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
                let until = start.wrapping_add(i64::from(seconds));
                let future = now > 0 && until > now.wrapping_add(300);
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
                let response = &self.buffer[..n];
                for &start in &starts[..count] {
                    if !acknowledged(response, id(&mut id_buf, start, &mac)?) {
                        return None;
                    }
                }
            }
            if consumed != offset {
                offset = consumed;
                let n = cursor(&mut self.buffer, account, offset);
                if n == 0 || !native::save(STATE, self.buffer.get(..n)?) {
                    return None;
                }
            }
            if end {
                break;
            }
        }
        Some(())
    }
}
