//! Copy the radio's borrowed names while holding RenderLock. Replays only
//! inspect this bank. They never ask the radio for a new status or failure.
use super::*;
use crate::{ble::copy_string, ble_runtime::svc, ui_settings::ble::Snapshot};
use core::ffi::c_char;
use xp_core::i18n::ids::*;
use xp_ui::settings::ble;

const LABELS: [u16; 16] = [
    STR_BT_PAGE_TURNER,
    STR_BT_SCAN,
    STR_BT_PAIRED_REMOTES,
    STR_BT_MAP_BUTTONS,
    STR_BT_STOP_SCAN,
    STR_SCANNING,
    STR_BT_NO_DEVICES,
    STR_BT_NO_REMOTES,
    STR_NEXT_PAGE,
    STR_PREV_PAGE,
    STR_BT_NEXT_CHAPTER,
    STR_BT_PREV_CHAPTER,
    STR_CONFIRM,
    STR_BACK,
    STR_READER_MENU,
    STR_SAVE_CLIPPING,
];
const NOTES: [u16; 5] = [
    STR_BT_CONNECT_REMOTE,
    STR_BT_NO_KEY,
    STR_BT_KEYS_NOT_SAVED,
    STR_BT_MAPPING_SAVED,
    STR_BT_MAPPING_CLEARED,
];

// The native receipt holds this descriptor's address until command storage
// is forgotten. Footer entries are mapped in place on each band preparation.
#[repr(C)]
pub(super) struct PaintedList {
    pub commands: *mut xp_ui::scene::Command,
    pub rows: *const list::DataRow,
    pub title: *const c_char,
    trailing: *const c_char,
    pub footer: [*const c_char; 4],
    pub capacity: u16,
    pub count: u16,
    section: u8,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<PaintedList>() == 40);

// The scan action precedes up to BleKeyboardHost::kMaxDiscovered peers.
// Reserve the row descriptors in the owner. Only names grow with discovery.
const MAX_ROWS: usize = 1 + 24;
pub(super) struct Bank {
    pub list: PaintedList,
    pub rows: [list::DataRow; MAX_ROWS],
    peers: Vec<[u8; 32]>,
    pub status: *const c_char,
    message: Snapshot,
    mapping: [[u8; 24]; 8],
    pub codes: [i16; MAX_ROWS],
}

impl Bank {
    pub unsafe fn init(p: *mut Self) {
        ptr::addr_of_mut!((*p).list).write_bytes(0, 1);
        ptr::addr_of_mut!((*p).rows).write_bytes(0, 1);
        ptr::addr_of_mut!((*p).peers).write(Vec::new());
        ptr::addr_of_mut!((*p).status).write(ptr::null());
        ptr::addr_of_mut!((*p).message).write_bytes(0, 1);
        ptr::addr_of_mut!((*p).mapping).write_bytes(0, 1);
        ptr::addr_of_mut!((*p).codes).write_bytes(0, 1);
    }

    #[inline(never)]
    pub unsafe fn refresh(&mut self, host: NativeHost, screen: &mut Screen) -> bool {
        let tr = |key| host.translate(key).as_ptr();
        let m = &screen.model;
        self.list.title = tr(LABELS[m.view as usize]);
        screen.status(&mut self.message);
        self.status = match self.message.status {
            0 => tr(STR_STATE_OFF),
            1 => self.message.failure.as_ptr().cast(),
            2 => tr(STR_BT_START_FAILED),
            3 => {
                copy_string(&mut self.message.failure, (svc().linked)().name.cast());
                self.message.failure.as_ptr().cast()
            }
            4 => tr(STR_CONNECTING),
            5 => tr(STR_SCANNING),
            _ => tr(STR_STATE_ON),
        };
        let (found, bonds) = if self.message.running != 0 {
            ((svc().found_count)(), (svc().bond_count)())
        } else {
            (0, 0)
        };
        self.peers.clear();
        let count = match screen.model.view {
            BLE_VIEW_SCAN => usize::from(found).max(1) + 1,
            BLE_VIEW_PAIRED => usize::from(bonds).max(1),
            BLE_VIEW_MAPPING => 8,
            _ => 4,
        };
        if count > self.codes.len()
            || self
                .peers
                .try_reserve_exact(usize::from(found) + usize::from(bonds))
                .is_err()
        {
            return false;
        }
        for i in 0..found {
            let name = (svc().found)(i).name;
            let mut copy = [0; 32];
            copy_string(&mut copy, name.cast());
            self.peers.push(copy);
        }
        for i in 0..bonds {
            let p = (svc().bond)(i);
            let mut copy = [0; 32];
            copy_string(&mut copy, if *p.name == 0 { p.addr } else { p.name.cast() });
            self.peers.push(copy);
        }
        let mut bindings = [0; 8];
        let mut spec = ble::Row::default();
        for i in 0..count {
            if screen.row(found, bonds, i as u16, &mut spec, &mut bindings) == 0 {
                return false;
            }
            self.codes[i] = spec.code;
            let label = if spec.label < 16 {
                tr(LABELS[spec.label as usize])
            } else {
                self.peers[(spec.label - 16) as usize].as_ptr().cast()
            };
            let subtitle = match spec.subtitle {
                1 => self.status,
                2 => tr(STR_BT_CONNECT_REMOTE),
                3 => tr(STR_BT_PRESS_REMOTE),
                4 if screen.model.note != 0 => tr(NOTES[usize::from(screen.model.note - 1)]),
                _ => ptr::null(),
            };
            let value = match spec.value {
                1 => tr(STR_FORGET_BUTTON),
                2 if bindings[i] != 0 => {
                    let out = &mut self.mapping[i];
                    format(out, bindings[i], host.translate(STR_BT_HOLD).to_bytes());
                    out.as_ptr().cast()
                }
                2 => tr(STR_NOT_SET),
                _ => ptr::null(),
            };
            self.rows[i] = list::DataRow {
                label,
                subtitle,
                value,
                enabled: spec.enabled,
                toggle: spec.toggle,
                checked: spec.checked,
                ..Default::default()
            };
        }
        self.list.count = count as u16;
        self.list.rows = self.rows.as_ptr();
        true
    }
}

// Same 24-byte, NUL-terminated display field as the binding editor.
fn format(out: &mut [u8; 24], code: u32, hold: &[u8]) {
    fn number(buf: &mut [u8], n: u8) -> usize {
        let mut i = 0;
        if n >= 100 {
            buf[i] = b'0' + n / 100;
            i += 1
        }
        if n >= 10 {
            buf[i] = b'0' + n / 10 % 10;
            i += 1
        }
        buf[i] = b'0' + n % 10;
        i + 1
    }
    let [key, index, report, _] = code.to_le_bytes();
    let mut i = 0;
    if index == 0xff {
        out[..2].copy_from_slice(b"0x");
        i = 2;
    } else {
        if code & crate::ble::ANY_REPORT == 0 {
            i = number(out, report);
            out[i] = b':';
            i += 1;
        }
        i += number(&mut out[i..], index);
        out[i] = b'=';
        i += 1;
    }
    let hex = b"0123456789ABCDEF";
    out[i] = hex[usize::from(key >> 4)];
    out[i + 1] = hex[usize::from(key & 15)];
    i += 2;
    if code & crate::ble::HOLD_BIT != 0 {
        out[i] = b' ';
        i += 1;
        let n = hold.len().min(23 - i);
        out[i..i + n].copy_from_slice(&hold[..n]);
        i += n;
    }
    out[i] = 0;
}
