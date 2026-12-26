#![forbid(unsafe_code)]
//! Defaults for the pinned SDK's BleRemoteProfiles.h. KeyBindingTest compares
//! these slots, including unused entries, with the SDK's logical keys.
#![forbid(unsafe_code)]

use super::{RemoteTable, ANY_REPORT};

const NEXT: u32 = 1 << 28;
const PREV: u32 = 2 << 28;
const NEXT_CHAPTER: u32 = 3 << 28;
const PREV_CHAPTER: u32 = 4 << 28;

pub(super) static FREE3: RemoteTable = RemoteTable {
    addr: [0; 18],
    count: 2,
    bindings: [
        NEXT_CHAPTER | ANY_REPORT | 0x000102,
        PREV_CHAPTER | ANY_REPORT | 0x000008,
        0,
        0,
        0,
        0,
        0,
        0,
    ],
};

static KEYPAGE: RemoteTable = RemoteTable {
    addr: [0; 18],
    count: 4,
    bindings: [
        NEXT | 0x030002,
        PREV | 0x030001,
        NEXT | 0x030004,
        PREV | 0x030008,
        0,
        0,
        0,
        0,
    ],
};

pub(super) fn lookup(name: &[u8]) -> Option<&'static RemoteTable> {
    if name.starts_with(b"Free3") {
        Some(&FREE3)
    } else if name.starts_with(b"BOOX Keypage") {
        Some(&KEYPAGE)
    } else {
        None
    }
}
