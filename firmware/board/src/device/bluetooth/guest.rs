//! RadioPort ABI. No borrowed guest pointer crosses an executor boundary.
use super::{COMMAND, Command, FORGET, Failure, Phase, START, State, edit, millis};
use crate::device::delay;
use core::ffi::{CStr, c_char};
use crust_bluetooth::{Edge, Key, Peer, Scan};
use crust_board::radio::WIFI_DEMAND;
use esp_rtos::thread::ThreadSpawner;

unsafe extern "C" {
    fn xp_ble_start_task();
}
#[cfg(not(feature = "esp32c61"))]
#[esp_hal::ram(unstable(rtc_fast, persistent))]
static mut MEMO: u32 = 0;

#[unsafe(no_mangle)]
extern "C" fn board_ble_memo() -> *mut u32 {
    &raw mut MEMO
}

#[unsafe(no_mangle)]
extern "C" fn board_ble_spawn() -> bool {
    let Ok(thread) = ThreadSpawner::try_new(6144) else {
        edit(|s| s.failure = Some(Failure::Memory));
        return false;
    };
    thread
        .with_name("ble-start")
        .with_priority(2)
        .spawn(|| {
            // SAFETY: xp_ble_start_async already owns the single start ticket.
            unsafe { xp_ble_start_task() };
        })
        .detach();
    true
}

#[unsafe(no_mangle)]
extern "C" fn board_ble_begin() -> bool {
    if WIFI_DEMAND.requested() {
        return false;
    }
    let start = edit(|s| {
        if s.phase != Phase::Off {
            return false;
        }
        s.phase = Phase::Starting;
        s.failure = None;
        true
    });
    if start {
        COMMAND.reset();
        let started = millis();
        START.signal(());
        while edit(|s| s.phase == Phase::Starting) {
            if millis().wrapping_sub(started) > 5000 {
                board_ble_end(0);
                return false;
            }
            delay(2);
        }
    }
    board_ble_running()
}

#[unsafe(no_mangle)]
extern "C" fn board_ble_end(timeout: u32) -> bool {
    let now = millis();
    edit(|s| {
        if s.phase != Phase::Off {
            s.phase = Phase::Stopping;
            COMMAND.signal(Command::Stop);
        }
    });
    while edit(|s| s.phase != Phase::Off) {
        if millis().wrapping_sub(now) >= timeout.min(2000) {
            return false;
        }
        delay(2);
    }
    true
}

#[unsafe(no_mangle)]
extern "C" fn board_ble_running() -> bool {
    edit(|s| s.phase == Phase::Running)
}
#[unsafe(no_mangle)]
extern "C" fn board_ble_stopping() -> bool {
    edit(|s| s.phase == Phase::Stopping)
}
#[unsafe(no_mangle)]
extern "C" fn board_ble_linked() -> bool {
    edit(|s| s.linked.is_some())
}
#[unsafe(no_mangle)]
extern "C" fn board_ble_connecting() -> bool {
    edit(|s| s.connecting.is_some())
}
#[unsafe(no_mangle)]
extern "C" fn board_ble_scanning() -> bool {
    edit(|s| s.scanning)
}

#[unsafe(no_mangle)]
extern "C" fn board_ble_key(out: &mut Key) -> bool {
    edit(|s| s.reports.key()).is_some_and(|k| {
        *out = k;
        true
    })
}
#[unsafe(no_mangle)]
extern "C" fn board_ble_raw(out: &mut Edge) -> bool {
    edit(|s| s.reports.edge()).is_some_and(|e| {
        *out = e;
        true
    })
}

impl State {
    fn dial(&mut self, peer: Peer) {
        self.connecting = Some(peer.addr);
        self.scanning = false;
        self.failure = None;
        COMMAND.signal(Command::Connect(peer));
    }
    fn saved(&self, addr: &[u8]) -> Option<Peer> {
        self.bonds
            .entries()
            .iter()
            .map(|b| b.peer)
            .find(|p| p.matches(addr))
    }
}

#[unsafe(no_mangle)]
extern "C" fn board_ble_poll() {
    let now = millis();
    edit(|s| {
        s.reports.poll(now);
        if s.phase == Phase::Running
            && !s.scanning
            && s.connecting.is_none()
            && s.linked.is_none()
            && let Some(peer) = s.reconnect.due(&s.bonds, now)
        {
            s.dial(peer);
        }
    })
}

#[unsafe(no_mangle)]
extern "C" fn board_ble_scan(duration: u32) {
    edit(|s| {
        if s.phase != Phase::Running {
            return;
        }
        if duration == 0 {
            if s.scanning {
                COMMAND.signal(Command::Idle);
            }
            s.scanning = false;
        } else {
            s.scan = Scan::default();
            s.scanning = true;
            s.reconnect.cancel(false, millis());
            COMMAND.signal(Command::Scan(duration));
        }
    });
}

#[unsafe(no_mangle)]
unsafe extern "C" fn board_ble_arm(addr: *const c_char) -> bool {
    // SAFETY: the application lends its terminated settings address for this call.
    let addr = unsafe { CStr::from_ptr(addr) }.to_bytes();
    edit(|s| {
        if s.phase != Phase::Running || s.scanning || s.connecting.is_some() || s.linked.is_some() {
            return false;
        }
        let Some(peer) = s.saved(addr) else {
            // Settings from the Arduino build have no corresponding new bond.
            s.reconnect.cancel(true, millis());
            return false;
        };
        s.reconnect.arm(peer, millis())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn board_ble_connect(addr: *const c_char) -> bool {
    // SAFETY: the loop holds a terminated copy of the selected address.
    let addr = unsafe { CStr::from_ptr(addr) }.to_bytes();
    edit(|s| {
        if s.phase != Phase::Running {
            return false;
        }
        let peer = s
            .scan
            .peers()
            .find(|p| p.matches(addr))
            .or_else(|| s.saved(addr));
        let Some(peer) = peer else {
            return false;
        };
        s.reconnect.cancel(false, millis());
        s.dial(peer);
        true
    })
}

#[unsafe(no_mangle)]
extern "C" fn board_ble_disconnect() {
    edit(|s| {
        if s.phase == Phase::Running {
            s.reconnect.cancel(true, millis());
            COMMAND.signal(Command::Idle);
        }
    });
}

#[unsafe(no_mangle)]
unsafe extern "C" fn board_ble_forget(addr: *const c_char) {
    // SAFETY: the loop holds a terminated copy from the paired list.
    let addr = unsafe { CStr::from_ptr(addr) }.to_bytes();
    edit(|s| {
        if s.phase == Phase::Running
            && let Some(peer) = s.saved(addr)
        {
            s.forget = Some(peer.addr);
            FORGET.signal(());
        }
    });
    while edit(|s| s.forget.is_some()) {
        delay(2);
    }
}

#[unsafe(no_mangle)]
extern "C" fn board_ble_count(bonds: bool) -> u8 {
    edit(|s| {
        if bonds {
            s.bonds.entries().len()
        } else {
            s.scan.peers().len()
        }
    }) as u8
}

#[repr(C)]
#[derive(Default)]
struct Label {
    addr: [u8; 18],
    name: [u8; 32],
}
#[unsafe(no_mangle)]
extern "C" fn board_ble_peer(kind: u8, index: u8) -> Label {
    let peer = edit(|s| match kind {
        0 => s.linked,
        1 => s.bonds.entries().get(index as usize).map(|b| b.peer),
        _ => s.scan.peers().nth(index as usize),
    });
    peer.map_or_else(Label::default, |p| Label {
        addr: p.address(),
        name: p.name,
    })
}

#[unsafe(no_mangle)]
extern "C" fn board_ble_failure() -> *const c_char {
    match edit(|s| s.failure.take()) {
        None => return core::ptr::null(),
        Some(Failure::Controller | Failure::Connection) => c"Connection failed",
        Some(Failure::Timeout) => c"Connect timeout",
        Some(Failure::NotHid) => c"Not a HID device",
        Some(Failure::Security | Failure::Storage) => c"Pairing failed",
        Some(Failure::Input) => c"No HID input report",
        Some(Failure::Memory) => c"Memory error",
    }
    .as_ptr()
}

// The C61 has no RTC fast RAM. Only software resets preserve these words.
// SAFETY: preview/runtime.x reserves the section outside the cleared BSS.
#[cfg(feature = "esp32c61")]
#[unsafe(link_section = ".boot_memo")]
static mut MEMO: u32 = 0;
