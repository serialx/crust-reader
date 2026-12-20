//! Stable rows and strings are borrowed by the painted-list receipt until
//! the next render or exit. Never resample the RTC during replay.
use super::*;
use crate::app::epub::manual_sync::paint::metrics;
use xp_ui::{runtime::Publication, settings::clock::offset};

pub(super) struct Paint {
    frame: Frame,
    list: PaintedList,
    commands: Commands<NativeMemory>,
    rows: Vec<list::DataRow>,
    offsets: Vec<[u8; 10]>,
    time: [u8; 9],
    current: [u8; 64],
}

impl Paint {
    pub(super) unsafe fn init(p: *mut Self) {
        ptr::addr_of_mut!((*p).frame).write_bytes(0, 1);
        ptr::addr_of_mut!((*p).list).write_bytes(0, 1);
        ptr::addr_of_mut!((*p).commands).write(Commands::new());
        ptr::addr_of_mut!((*p).rows).write(Vec::new());
        ptr::addr_of_mut!((*p).offsets).write(Vec::new());
        ptr::addr_of_mut!((*p).time).write([0; 9]);
        ptr::addr_of_mut!((*p).current).write([0; 64]);
    }

    pub(super) unsafe fn allocate(&mut self, screen: Screen, count: u16) -> bool {
        let n = usize::from(count);
        if !self.commands.reserve(screen.commands()) || self.rows.try_reserve_exact(n).is_err() {
            return false;
        }
        self.rows.resize(n, list::DataRow::default());
        self.list.count = count;
        if screen == Screen::Timezone {
            if self.offsets.try_reserve_exact(n).is_err() {
                return false;
            }
            let f = fields();
            let zones = core::slice::from_raw_parts(f.zones, n);
            for zone in zones {
                self.offsets.push(offset(zone.quarters));
            }
            for ((row, zone), value) in self.rows.iter_mut().zip(zones).zip(&self.offsets) {
                row.label = zone.name;
                row.value = value.as_ptr().cast();
            }
        }
        true
    }

    fn forget(&self) {
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        app::scene::forget_command_source((
            self.commands.pointer(),
            self.commands.capacity().into(),
        ));
    }

    pub(super) fn release(&mut self) {
        self.forget();
        self.commands.clear();
    }

    #[inline(never)]
    unsafe fn menu(&mut self, clock: &Clock, host: &NativeHost) {
        let f = fields();
        let tr = |id| host.translate(id).as_ptr();
        for (row, id) in self.rows.iter_mut().zip([
            STR_TIMEZONE,
            STR_CLOCK_DST,
            STR_CLOCK_FORMAT,
            STR_CLOCK_IN_HEADER,
            STR_CLOCK_SYNC_NOW,
        ]) {
            row.label = tr(id);
        }
        self.rows[CLOCK_TIMEZONE as usize].value = (*f.zones.add(f.active.into())).name;
        self.rows[CLOCK_DST as usize].value = tr(match *f.dst {
            1 => STR_STATE_ON,
            2 => STR_STATE_OFF,
            _ => STR_CLOCK_DST_AUTO,
        });
        let twelve = *f.format == 1;
        self.rows[CLOCK_FORMAT as usize].value = tr(if twelve {
            STR_CLOCK_FORMAT_12H
        } else {
            STR_CLOCK_FORMAT_24H
        });
        let toggle = &mut self.rows[CLOCK_SHOW_ON_HOME as usize];
        toggle.toggle = 1;
        toggle.checked = u8::from(*f.header != 0);
        self.rows[CLOCK_SYNC as usize].value =
            if *f.synced != 0 && clock.time(twelve, &mut self.time) {
                self.time.as_ptr().cast()
            } else {
                tr(STR_NOT_SET)
            };
    }

    fn sync(&mut self, host: &NativeHost, time: &[u8; 9]) {
        for (row, id) in self.rows.iter_mut().zip([
            STR_CLOCK_SYNCING,
            STR_CLOCK_SYNC_OK,
            STR_CLOCK_SYNC_NO_WIFI,
            STR_CLOCK_SYNC_FAIL,
        ]) {
            row.label = host.translate(id).as_ptr();
        }
        if time[0] != 0 {
            let prefix = host.translate(STR_CURRENT_TIME).to_bytes();
            let bytes = prefix.iter().chain(b" ").chain(time).copied();
            for (out, b) in self.current[..63].iter_mut().zip(bytes) {
                *out = b;
            }
            self.rows[1].value = self.current.as_ptr().cast();
        }
        self.rows[2].value = host.translate(STR_CLOCK_SYNC_NO_WIFI_HINT).as_ptr();
        self.rows[3].value = host.translate(STR_CHECK_SERIAL_OUTPUT).as_ptr();
    }
}

impl Clock {
    #[inline(never)]
    pub(super) fn draw(&self) {
        unsafe {
            let paint = &mut *self.paint.get();
            paint.forget();
            if !metrics(self.app, true, || self.build(paint)) {
                self.model
                    .with(|m| m.nav.reject(cfg!(feature = "band-only")));
            }
        }
    }

    #[inline(never)]
    unsafe fn build(&self, paint: &mut Paint) -> bool {
        let host = NativeHost { app: self.app };
        let (snapshot, time) = self.model.with(|m| (m.nav.state, m.synced));
        let title = match self.screen {
            Screen::Menu => {
                paint.menu(self, &host);
                STR_CLOCK
            }
            Screen::Timezone => STR_TIMEZONE,
            Screen::Sync => {
                paint.sync(&host, &time);
                STR_CLOCK_SYNC
            }
        };
        paint.list.title = host.translate(title).as_ptr();
        paint.list.rows = paint.rows.as_ptr();
        let frame = &mut paint.frame;
        frame.snapshot = snapshot;
        let Some(prepared) = frame.prepare(
            self.app,
            &mut paint.list,
            &mut paint.commands,
            self.screen as u8,
            STR_SELECT,
        ) else {
            return false;
        };
        let status = self.model.with(|m| {
            m.nav
                .publish(&frame.next, frame.snapshot.pending_scroll, frame.hits)
        });
        if status == Publication::Stale {
            self.app.request(false);
        }
        prepared.finish(self.app, true);
        true
    }
}
