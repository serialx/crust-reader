#![allow(unsafe_code)]
use super::{
    driver,
    hits::Hits,
    network,
    state::State,
    view::{self, Layout},
};
use crate::settings::view::{Resources, Row};
use crate::{
    ffi::{Buffer, SceneView},
    model::{Effect, Input, Interest, ListState},
    runtime::{Publication, SceneGate},
    scene::{Arena, Error, Refresh},
};
use core::ffi::{c_char, c_void};
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DataRow {
    pub label: *const c_char,
    pub subtitle: *const c_char,
    pub value: *const c_char,
    pub heading: *const c_char,
}
impl Default for DataRow {
    fn default() -> Self {
        Self {
            label: core::ptr::null(),
            subtitle: core::ptr::null(),
            value: core::ptr::null(),
            heading: core::ptr::null(),
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Services {
    pub context: *mut c_void,
    pub row: Option<unsafe extern "C" fn(*mut c_void, u16, *mut DataRow) -> u8>,
    pub text: Option<unsafe extern "C" fn(*mut c_void, u32) -> *const c_char>,
    pub width: Option<unsafe extern "C" fn(*mut c_void, *const c_char, i32, u8) -> i32>,
    pub height: Option<unsafe extern "C" fn(*mut c_void, *const c_char, i32, u8, u8, i16) -> i32>,
    pub line: Option<unsafe extern "C" fn(*mut c_void, i32) -> i32>,
    pub count: u16,
    pub reserved: u16,
}
fn metric(v: i32) -> Result<i32, Error> {
    if (0..=32767).contains(&v) {
        Ok(v)
    } else {
        Err(Error::Invalid)
    }
}
impl Services {
    pub fn data(&self, index: u16) -> Result<DataRow, Error> {
        if index >= self.count {
            return Err(Error::Invalid);
        }
        let mut row = DataRow::default();
        if unsafe { self.row.ok_or(Error::Invalid)?(self.context, index, &mut row) } == 0
            || row.label.is_null()
        {
            return Err(Error::Invalid);
        }
        Ok(row)
    }
    fn text(&self, handle: u32) -> Result<*const c_char, Error> {
        let p = if handle >= 0x8000_0000 {
            unsafe { self.text.ok_or(Error::Invalid)?(self.context, handle) }
        } else {
            let h = handle.checked_sub(1).ok_or(Error::Invalid)?;
            let d = self.data(u16::try_from(h / 4).map_err(|_| Error::Invalid)?)?;
            match h % 4 {
                0 => d.label,
                1 => d.subtitle,
                2 => d.value,
                _ => d.heading,
            }
        };
        if p.is_null() {
            Err(Error::Invalid)
        } else {
            Ok(p)
        }
    }
}
impl Resources for Services {
    fn window(&mut self, _: u16, _: u16) -> Result<(), Error> {
        Ok(())
    }
    fn row(&mut self, i: u16) -> Result<Row, Error> {
        let d = self.data(i)?;
        let h = u32::from(i) * 4 + 1;
        Ok(Row {
            label: h,
            subtitle: if d.subtitle.is_null() { 0 } else { h + 1 },
            value: if d.value.is_null() { 0 } else { h + 2 },
            enabled: 1,
            ..Row::default()
        })
    }
    fn width(&mut self, h: u32, f: i32, b: u8) -> Result<i32, Error> {
        metric(unsafe { self.width.ok_or(Error::Invalid)?(self.context, self.text(h)?, f, b) })
    }
    fn height(&mut self, h: u32, f: i32, b: u8, l: u8, w: i16) -> Result<i32, Error> {
        metric(unsafe {
            self.height.ok_or(Error::Invalid)?(self.context, self.text(h)?, f, b, l, w)
        })
    }
    fn line(&mut self, f: i32) -> Result<i32, Error> {
        metric(unsafe { self.line.ok_or(Error::Invalid)?(self.context, f) })
    }
}
/// # Safety
/// Pointers follow the catalog ABI's aligned, disjoint borrowed-descriptor contract.
pub unsafe fn init(s: *mut State, k: u8, i: i32, p: u8) -> u16 {
    if let Some(s) = unsafe { s.as_mut() } {
        *s = State::new(k, i, p);
    }
    super::presentation::initial_capacity(k)
}
/// # Safety
/// Pointers follow the catalog ABI borrowing contract.
pub unsafe fn interest(s: *const State, t: u32, frame: *mut Interest) -> u8 {
    let Some(s) = (unsafe { s.as_ref() }) else {
        return 0;
    };
    if !frame.is_null() {
        unsafe { frame.write(s.interest(t)) };
    }
    u8::from(driver::long_touch(s))
}
/// # Safety
/// All descriptors are borrowed under the model lock. Null hits mean routing is closed.
pub unsafe fn update(
    s: *mut State,
    gate: *const SceneGate,
    hits: *const Hits,
    i: *const Input,
    facts: driver::Facts,
) -> Effect {
    let (Some(state), Some(gate), Some(input)) =
        (unsafe { s.as_mut() }, unsafe { gate.as_ref() }, unsafe {
            i.as_ref()
        })
    else {
        return Effect::default();
    };
    let event = match input.reserved {
        0 => driver::Event::Frame(*input),
        1 => driver::Event::LongTouch(input.touch_x, input.touch_y),
        2 => driver::Event::Rejected(*input),
        _ => return Effect::default(),
    };
    let delivery = driver::update(state, gate, unsafe { hits.as_ref() }, event, facts);
    Effect {
        reserved: [
            delivery.feedback as u8,
            network::input(state.kind, &delivery) as u8,
        ],
        kind: delivery.action as u8,
        value: delivery.value,
        invalidate: u8::from(delivery.invalidate),
    }
}
/// # Safety
/// State and gate are exclusive under the model lock. Painted state and next
/// viewport are borrowed only on success and must be disjoint from both.
pub unsafe fn publish(
    state: *mut State,
    gate: *mut SceneGate,
    painted: *const State,
    next: *const ListState,
    event: u8,
) -> u8 {
    let (Some(state), Some(gate)) = (unsafe { state.as_mut() }, unsafe { gate.as_mut() }) else {
        return 0;
    };
    if event == 0 {
        if let (Some(painted), Some(next)) = (unsafe { painted.as_ref() }, unsafe { next.as_ref() })
        {
            return u8::from(driver::publish(state, gate, painted, next) == Publication::Current);
        }
    }
    driver::reject(state, gate, event == 2);
    0
}
/// # Safety
/// Descriptors and strings are aligned and valid through the call. Mutable output
/// and scratch descriptors are exclusive and disjoint; callbacks cannot reenter.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub unsafe fn view(
    s: *const State,
    l: *const Layout,
    r: *const Services,
    b: *const Buffer,
    n: *mut ListState,
    o: *mut SceneView,
    h: *mut Hits,
) -> u8 {
    let (Some(s), Some(l), Some(r), Some(b)) = (
        unsafe { s.as_ref() },
        unsafe { l.as_ref() },
        unsafe { r.as_ref() },
        unsafe { b.as_ref() },
    ) else {
        return 0;
    };
    if n.is_null()
        || o.is_null()
        || h.is_null()
        || b.commands.is_null()
        || b.command_capacity > 256
        || b.hit_capacity != 0
        || r.row.is_none()
        || r.text.is_none()
        || r.width.is_none()
        || r.height.is_none()
        || r.line.is_none()
    {
        return 0;
    }
    let mut state = *s;
    for pass in 0..9 {
        let commands =
            unsafe { core::slice::from_raw_parts_mut(b.commands, usize::from(b.command_capacity)) };
        let mut routing = Hits::default();
        let Ok(mut arena) = Arena::with_hit_sink(commands, &mut routing) else {
            return 0;
        };
        let next = match view::view(&mut arena, state, *l, *r) {
            Ok(n) => n,
            Err(Error::Capacity) => return 2,
            Err(_) => return 0,
        };
        state.list = next;
        if next.follow != 0 && pass < 8 {
            continue;
        }
        let Ok(scene) = arena.finish(Refresh::Fast, 1) else {
            return 0;
        };
        let count = scene.commands.len() as u16;
        unsafe {
            n.write(next);
            h.write(routing);
            o.write(SceneView {
                commands: b.commands,
                text: core::ptr::null(),
                interactions: core::ptr::null(),
                generation: 1,
                command_count: count,
                text_len: 0,
                interaction_count: 0,
                refresh: 1,
                reserved: 0,
            });
        }
        return 1;
    }
    0
}
/// # Safety
/// Pointers follow the private catalog ABI borrowing contract.
pub unsafe fn select(s: *mut State, event: u8, value: i32) -> Effect {
    let Some(s) = (unsafe { s.as_mut() }) else {
        return Effect::default();
    };
    let (action, value) = s.selection(event, value);
    Effect {
        kind: action as u8,
        value,
        ..Effect::default()
    }
}
/// # Safety
/// Pointers follow the private catalog ABI borrowing contract.
pub unsafe fn mode(s: *mut State, m: u8) {
    if let Some(s) = unsafe { s.as_mut() } {
        s.set_mode(m);
    }
}
/// # Safety
/// Pointers follow the private catalog ABI borrowing contract.
pub unsafe fn awake(s: *const State) -> u8 {
    unsafe { s.as_ref() }.map_or(0, |s| u8::from(s.awake()))
}
/// # Safety
/// A non-null model must be exclusively borrowed under ModelLock.
pub unsafe fn network(s: *mut State, event: u8, value: u32, extra: u32, now: u32) -> u8 {
    use network::Event;
    let event = match event {
        0 => Event::Address {
            nonzero: value != 0,
            retry: extra != 0,
        },
        1 => Event::WifiResult {
            cancelled: value != 0,
        },
        2 => Event::SearchResult {
            cancelled: value != 0,
        },
        3 => Event::Pump {
            back: value != 0,
            home: extra != 0,
        },
        4 => Event::Prepare,
        5 => Event::FreeHeap(value),
        6 => Event::LargestBlock {
            bytes: value,
            post: extra != 0,
        },
        7 => Event::GetResult(value),
        8 => Event::Finish {
            result: value,
            home: extra != 0,
        },
        9 => Event::Exit {
            radio_on: value != 0,
        },
        10 => Event::Progress {
            downloaded: value,
            total: extra,
            now,
        },
        11 => Event::WifiStatus {
            connected: value != 0,
        },
        12 => Event::WifiAllocated(value != 0),
        13 => Event::KeyboardAllocated(value != 0),
        14 => Event::BeginDownload,
        _ => return 0,
    };
    network::next(unsafe { s.as_mut() }, event) as u8
}
