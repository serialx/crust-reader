// SAFETY(unsafe_code): The native input manager and its borrowed latch storage live for the boot.
//! Logical buttons for the current debounced frame. A live reader and a
//! snapshot use the same resolver. Neither polls the hardware.
use core::cell::Cell;

#[repr(C)]
pub(crate) struct Latches {
    fired: Cell<u16>,
    suppressed: Cell<u16>,
    click: Cell<u8>,
}

#[repr(C)]
struct Layout {
    front: [u8; 4],
    orientation: u8,
    follow: u8,
    side: u8,
    side_follow: u8,
}

// SAFETY: The loop task owns the manager from recovery through shutdown.
// These leaves borrow its current GPIO and renderer, without advancing either.
// No leaf retains a Rust pointer or makes a call into the activity owner.
unsafe extern "C" {
    safe fn xp_native_button_layout() -> Layout;
    safe fn xp_native_front_order() -> u32;
    safe fn xp_native_button_latches() -> &'static Latches;
    safe fn xp_native_button_probe(slot: u8, edge: u8) -> bool;
    safe fn xp_native_button_home(home: u8) -> bool;
    safe fn xp_native_button_back() -> bool;
    safe fn xp_native_button_confirm() -> bool;
    safe fn xp_native_button_power_bound() -> bool;
    safe fn xp_native_button_duration(home: u8) -> u32;
    safe fn xp_native_button_haptic();
}

// C++ Button discriminants. Fired and suppressed bits use this order too.
pub(crate) const BACK: u8 = 0;
pub(crate) const CONFIRM: u8 = 1;
const LEFT: u8 = 2;
const RIGHT: u8 = 3;
const UP: u8 = 4;
const DOWN: u8 = 5;
const POWER: u8 = 6;
const PREV: u8 = 7;
const NEXT: u8 = 8;
const NAV_NEXT: u8 = 9;
const NAV_PREV: u8 = 10;
const SCREEN_LEFT: u8 = 11;

// Snapshot bits put the two navigation buttons before Left.
const WIRE: [u8; 15] = [
    BACK, CONFIRM, NAV_NEXT, NAV_PREV, LEFT, RIGHT, UP, DOWN, POWER, PREV, NEXT, 11, 12, 13, 14,
];

pub(crate) const PRESS: u8 = 0;
const RELEASE: u8 = 1;
const LONG: u8 = 2;
const HELD: u8 = 3;
const CONTROL: u8 = 4;

/// Copy the four borrowed pointers before writing. The first matching role
/// wins even if two roles use the same physical button.
#[inline(never)]
pub(crate) fn map_labels(labels: &mut [*const u8; 4]) {
    let layout = xp_native_button_layout();
    let mut roles = *labels;
    if layout.swapped() {
        roles.swap(2, 3);
    }
    for (label, id) in labels.iter_mut().zip(xp_native_front_order().to_ne_bytes()) {
        *label = match layout.front.iter().position(|&button| button == id) {
            Some(index) => roles[index],
            None => c"".as_ptr().cast(),
        };
    }
}

impl Layout {
    fn swapped(&self) -> bool {
        self.orientation >= 2 && self.follow != 0
    }

    // Follow bit 0 rotates directions. Touch also sets bit 1 for navigation alone.
    fn matches(&self, mut key: u8, edge: u8) -> bool {
        let probe = |slot| {
            if cfg!(feature = "serial-control") && edge >= CONTROL {
                slot == edge - CONTROL
            } else {
                xp_native_button_probe(slot, edge)
            }
        };
        if key >= SCREEN_LEFT {
            const AXES: [[u8; 4]; 4] = [
                [LEFT, RIGHT, UP, DOWN],
                [DOWN, UP, LEFT, RIGHT],
                [RIGHT, LEFT, DOWN, UP],
                [UP, DOWN, RIGHT, LEFT],
            ];
            let row = if self.follow & 1 != 0 {
                self.orientation
            } else {
                0
            };
            key = AXES[(row & 3) as usize][((key - SCREEN_LEFT) & 3) as usize];
        }
        match key {
            BACK..=RIGHT => probe(self.front[(key & 3) as usize]),
            UP..=POWER => probe(key),
            PREV | NEXT => match self.side {
                0 | 1 => {
                    let swapped = match self.orientation {
                        0 => false,
                        2 => true,
                        _ => self.side_follow != 0,
                    };
                    probe(UP + u8::from((key == NEXT) ^ swapped ^ (self.side == 1)))
                }
                3 | 4 if (key == NEXT) == (self.side == 3) => probe(UP) || probe(DOWN),
                _ => false,
            },
            _ => {
                let next = u8::from((key == NAV_NEXT) ^ self.swapped());
                probe(UP + next) || probe(self.front[(LEFT + next) as usize])
            }
        }
    }
}

pub(crate) fn nav_swapped() -> bool {
    xp_native_button_layout().swapped()
}

pub(crate) fn edge(key: u8, kind: u8, home: u8) -> bool {
    let click = xp_native_button_latches().click.get();
    let synthetic = match key {
        BACK => click == 2 || xp_native_button_back(),
        CONFIRM => click == 1 || home == 5 || xp_native_button_confirm(),
        RIGHT | NAV_NEXT => click == 3,
        LEFT | NAV_PREV => click == 4,
        POWER if kind == RELEASE && xp_native_button_power_bound() => return false,
        _ => false,
    };
    synthetic || xp_native_button_layout().matches(key, kind)
}

pub(crate) fn held(key: u8) -> bool {
    xp_native_button_layout().matches(key, HELD)
}

pub(crate) fn long(key: u8, threshold: u32, home: u8) -> bool {
    let state = xp_native_button_latches();
    let bit = 1u16 << key;
    if !held(key) || state.fired.get() & bit != 0 || xp_native_button_duration(home) < threshold {
        return false;
    }
    state.fired.set(state.fired.get() | bit);
    state.suppressed.set(state.suppressed.get() | bit);
    if xp_native_button_layout().matches(key, LONG) {
        xp_native_button_haptic();
    }
    true
}

// Resolve pending bits against the live layout of this poll or consume,
// never the layout from when the long press fired. Every bit is visited.
#[inline(never)]
fn clear_edges(bits: &Cell<u16>, kind: u8) -> bool {
    let old = bits.get();
    if old == 0 {
        return false;
    }
    let mut pending = old;
    for key in 0..15 {
        let bit = 1 << key;
        if old & bit != 0 && xp_native_button_layout().matches(key, kind) == (kind == RELEASE) {
            pending &= !bit;
        }
    }
    bits.set(pending);
    old != pending
}

pub(crate) fn finish() {
    clear_edges(&xp_native_button_latches().fired, HELD);
}

pub(crate) fn consume() -> bool {
    clear_edges(&xp_native_button_latches().suppressed, RELEASE)
}

/// Resolve all three observations against the same debounced frame.
pub(crate) fn back(home: u8, input: &mut xp_ui::model::Input) -> bool {
    if held(BACK) {
        input.held = xp_ui::model::BACK;
    }
    if edge(BACK, PRESS, home) {
        input.pressed = xp_ui::model::BACK;
    }
    xp_native_button_home(home)
}

pub(crate) fn sample(home: u8, input: &mut xp_ui::model::Input) {
    for (index, &key) in WIRE.iter().enumerate() {
        let bit = 1 << index;
        if edge(key, PRESS, home) {
            input.pressed |= bit;
        }
        if edge(key, RELEASE, home) {
            input.released |= bit;
        }
        if held(key) {
            input.held |= bit;
        }
    }
}

pub(crate) fn slot(index: u32) -> u32 {
    if index < 4 {
        xp_native_button_layout().front[index as usize].into()
    } else {
        index
    }
}

#[inline(never)]
pub(crate) fn popup(home: u8) -> u8 {
    let previous = edge(NAV_PREV, PRESS, home);
    let next = edge(NAV_NEXT, PRESS, home);
    let confirm = edge(CONFIRM, RELEASE, home);
    let back = edge(BACK, RELEASE, home);
    u8::from(previous) | u8::from(next) << 1 | u8::from(confirm) << 2 | u8::from(back) << 3
}

pub(crate) fn reader(mask: u32, kind: u8, threshold: u32, home: u8) -> u8 {
    if !mask.is_power_of_two() || mask & 0x7f3 == 0 || kind > LONG {
        return 0;
    }
    let Some(&key) = WIRE.get(mask.trailing_zeros() as usize) else {
        return 0;
    };
    query(key, kind, home, threshold)
}

// The native callers left are boot recovery, USB and serial control.
#[export_name = "xp_input_button"]
pub(crate) extern "C" fn query(key: u8, kind: u8, home: u8, threshold: u32) -> u8 {
    if key >= 15 {
        return 0;
    }
    u8::from(match kind {
        PRESS | RELEASE => edge(key, kind, home),
        LONG => long(key, threshold, home),
        HELD => held(key),
        #[cfg(not(feature = "serial-control"))]
        _ => return 255,
        #[cfg(feature = "serial-control")]
        _ => {
            let layout = xp_native_button_layout();
            return (0..POWER)
                .find(|slot| layout.matches(key, CONTROL + slot))
                .unwrap_or(255);
        }
    })
}
