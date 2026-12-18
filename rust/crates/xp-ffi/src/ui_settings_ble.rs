//! The main task owns the inline screen and the runtime's live settings.
//! Only the list adapter publishes rows. Screen changes stop the radio through
//! App::before_screen_change, including a pop after the last poll.
use crate::{
    ble::{
        clear, copy_string, learn, str_equal, xp_ble_editable_table, xp_ble_find, xp_ble_table_for,
        RemoteTable,
    },
    ble_runtime::{
        cfg, svc, xp_ble_forget, xp_ble_pair, xp_ble_poll_event, xp_ble_service, xp_ble_status,
        xp_ble_switch_off, xp_ble_switch_on, Peer, Status,
    },
    settings::save::save,
};
use core::mem::MaybeUninit;
use xp_ui::settings::{
    ble,
    protocol::{BleUpdate::*, *},
};

#[repr(C)]
pub struct Screen {
    model: ble::State,
    last_repaint: u32,
    learn_addr: [u8; 18],
}
#[repr(C)]
pub struct Snapshot {
    failure: [u8; 48],
    running: u8,
    status: u8,
}
const _: () = {
    assert!(size_of::<Screen>() == 48 && core::mem::offset_of!(Screen, learn_addr) == 28);
    assert!(size_of::<Snapshot>() == 50);
};

unsafe fn now() -> u32 {
    (svc().now)()
}
unsafe fn status() -> Status {
    let mut out = MaybeUninit::uninit();
    xp_ble_status(out.as_mut_ptr());
    out.assume_init()
}
unsafe fn signature() -> u32 {
    let st = status();
    u32::from(st.running)
        | u32::from(st.scanning) << 1
        | u32::from(st.connected) << 2
        | u32::from(st.connecting) << 3
        | u32::from(st.stopping) << 4
        | u32::from((*cfg()).enabled != 0) << 5
        | u32::from((svc().bond_count)()) << 8
        | u32::from((svc().found_count)()) << 16
}
unsafe fn editable(peer: Peer) -> *mut RemoteTable {
    let c = cfg();
    xp_ble_editable_table(
        (*c).remotes.as_mut_ptr(),
        &mut (*c).remote_count,
        peer.addr,
        peer.name,
        svc().default_table,
    )
}

impl Screen {
    unsafe fn activate(&mut self, code: i16) -> BleUpdate {
        let effect = self
            .model
            .activate(code, (*cfg()).enabled != 0, status().scanning);
        let index = effect.value as u8;
        match effect.kind {
            BLE_EFFECT_TOGGLE => {
                (*cfg()).enabled = index;
                if index != 0 {
                    xp_ble_switch_on();
                } else {
                    xp_ble_switch_off();
                }
                save();
            }
            BLE_EFFECT_SCAN => {
                (svc().scan)(effect.value as u32);
                if self.model.view == BLE_VIEW_MENU {
                    return OpenScan;
                }
            }
            BLE_EFFECT_SHOW => {
                return if index == BLE_VIEW_PAIRED {
                    OpenPaired
                } else {
                    OpenMapping
                }
            }
            BLE_EFFECT_PAIR => {
                // Both SDK strings belong to the scan list. Stop may invalidate them.
                let peer = (svc().found)(index);
                let mut addr = [0; 18];
                let mut name = [0; 32];
                copy_string(&mut addr, peer.addr);
                copy_string(&mut name, peer.name.cast());
                (svc().scan)(0);
                xp_ble_pair(addr.as_ptr(), name.as_ptr());
                return OpenMenu;
            }
            BLE_EFFECT_FORGET => {
                let mut addr = [0; 18];
                copy_string(&mut addr, (svc().bond)(index).addr);
                if xp_ble_forget(addr.as_ptr()) {
                    save();
                }
            }
            BLE_EFFECT_LEARN if index < 8 && status().connected => {
                let mut ev = MaybeUninit::uninit();
                while xp_ble_poll_event(ev.as_mut_ptr()) {}
                self.model.begin(effect.value, true, now());
                copy_string(&mut self.learn_addr, (svc().linked)().addr);
            }
            _ => {}
        }
        Repaint
    }

    unsafe fn clear(&mut self, index: i32) -> BleUpdate {
        let action = self.model.clear(index);
        if action == 0 {
            return Idle;
        }
        if status().connected {
            if let Some(table) = editable((svc().linked)()).as_mut() {
                clear(table, action);
            }
        }
        if action == ble::action(0) {
            (*cfg()).next_key_usage = 0;
        }
        if action == ble::action(1) {
            (*cfg()).prev_key_usage = 0;
        }
        save();
        Repaint
    }

    unsafe fn learning_peer(&mut self) -> Option<Peer> {
        let peer = (svc().linked)();
        if status().connected && str_equal(peer.addr, self.learn_addr.as_ptr(), 18) {
            return Some(peer);
        }
        self.model.step(BLE_EVENT_DISCONNECTED, 0, 0, now());
        None
    }

    unsafe fn keep(&mut self, hold: bool) {
        let Some(peer) = self.learning_peer() else {
            return;
        };
        let result = if editable(peer)
            .as_mut()
            .is_some_and(|t| learn(t, self.model.action, self.model.code, hold))
        {
            save();
            BLE_EVENT_SAVED
        } else {
            BLE_EVENT_SAVE_FAILED
        };
        self.model.step(result, 0, 0, now());
    }

    unsafe fn learning(&mut self) -> bool {
        if self.learning_peer().is_none() {
            return true;
        }
        let action = self.model.action;
        let mut ev = MaybeUninit::uninit();
        while self.model.action == action && xp_ble_poll_event(ev.as_mut_ptr()) {
            let e = ev.assume_init_ref();
            let kind = if e.pressed {
                BLE_EVENT_PRESS
            } else if e.was_rest {
                BLE_EVENT_REST
            } else {
                BLE_EVENT_RELEASE
            };
            match self.model.step(kind, e.code, e.at_ms, now()) {
                1 => self.keep(false),
                2 => self.keep(true),
                _ => {}
            }
        }
        if self.model.action == action && self.model.step(BLE_EVENT_TICK, 0, 0, now()) == 1 {
            self.keep(false);
        }
        self.model.action != action
    }

    unsafe fn check_status(&mut self) -> BleUpdate {
        if signature() == self.model.shown_signature {
            return Idle;
        }
        let time = now();
        if time.wrapping_sub(self.last_repaint) < 5000 {
            return Idle;
        }
        self.last_repaint = time;
        Repaint
    }

    unsafe fn poll(&mut self) -> BleUpdate {
        if !self.model.poll(now()) {
            return Idle;
        }
        if (*cfg()).enabled != 0 && xp_ble_service() {
            save();
        }
        // Publish a terminal learning note before comparing the new signature.
        if self.model.action != 0 && self.learning() {
            return RepaintThenCheck;
        }
        self.check_status()
    }
}

/// # Safety
/// The main task lends its initialized screen exclusively for this call.
/// The runtime and settings store must be bound for the entire visit.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_settings_ble_step(
    screen: &mut Screen,
    event: u8,
    value: i32,
) -> BleUpdate {
    match event {
        BLE_VISIT => {
            if (*cfg()).enabled != 0 {
                xp_ble_switch_on();
            }
            Idle
        }
        BLE_ACTIVATE => screen.activate(value as i16),
        BLE_CLEAR => screen.clear(value),
        BLE_BACK => match screen.model.back() {
            2 => Finish,
            4 => {
                (svc().scan)(0);
                Reset
            }
            3 => Reset,
            _ => Repaint,
        },
        BLE_SHOW => {
            screen.model.show(value as u8);
            Repaint
        }
        BLE_POLL => screen.poll(),
        BLE_CHECK_STATUS => screen.check_status(),
        _ => Idle,
    }
}

/// # Safety
/// Main task under the render lock, with exclusive, disjoint screen and output.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_settings_ble_status(screen: &mut Screen, out: &mut Snapshot) {
    screen.model.shown_signature = signature();
    let st = status();
    let failed = (*cfg()).enabled != 0
        && !st.stopping
        && (svc().take_connect_failure)(out.failure.as_mut_ptr().cast(), out.failure.len());
    out.running = st.running.into();
    out.status = ble::status(screen.model.shown_signature as u8, failed);
}

/// # Safety
/// Main task under the render lock. Outputs are exclusive and disjoint from
/// the screen. The adapter starts at row zero after copying peer labels.
#[no_mangle]
pub unsafe extern "C" fn xp_ui_settings_ble_row(
    screen: &Screen,
    found: u8,
    bonds: u8,
    index: u16,
    out: &mut ble::Row,
    bindings: &mut [u32; 8],
) -> u8 {
    let s = &screen.model;
    if index == 0 {
        let peer = (svc().linked)();
        if s.view == BLE_VIEW_MAPPING {
            let c = cfg();
            let table = xp_ble_table_for(
                (*c).remotes.as_ptr(),
                (*c).remote_count,
                peer.addr,
                peer.name,
                svc().default_table,
            );
            for (i, binding) in bindings.iter_mut().enumerate() {
                *binding = 0;
                if !table.is_null() {
                    xp_ble_find(table, ble::action(i as i32), binding);
                }
            }
        }
    }
    let Some(row) = ble::row(s, s.shown_signature as u8, found, bonds, index) else {
        return 0;
    };
    *out = row;
    1
}
