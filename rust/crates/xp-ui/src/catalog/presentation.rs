#![allow(unsafe_code)]
//! A visit owns one command arena. The model lock gates publication, the
//! resource lock protects row loans and the render lock protects detached
//! commands through the panel wait and subsequent replay.
use super::{
    ffi::{self, Services},
    hits::Hits,
    state::*,
    view::{Layout, FOOTER},
};
use crate::{
    ffi::{Buffer, SceneView},
    model::ListState,
    scene::{Command, Kind, Rect},
};
use core::{
    ffi::{c_char, CStr},
    mem::size_of,
    ptr, slice,
};

const _: () = assert!(core::mem::offset_of!(Labels, strings) == 2 * size_of::<usize>() + 5);

type Text = *const c_char;
type Flash = unsafe extern "C" fn(Text) -> u8;
const INLINE: usize = 200;
const LIMIT: u16 = 128;
const MODAL: u16 = 24;
const QR: u32 = 0x8000_0017;
const URL: u32 = 0x8000_0014;
const MODAL_FOOTER: u32 = 0x8000_001c;

pub fn initial_capacity(kind: u8) -> u16 {
    match kind {
        HUB => 16,
        BROWSER | PLUGINS => 48,
        _ => 32,
    }
}

#[repr(u32)]
#[derive(PartialEq, Debug)]
enum Outcome {
    Invalid,
    Ready,
    Grow,
    Popup,
    Rows,
    Buffer,
    Bands,
    SaveError,
    Label,
    Clip,
    Spill,
}

#[repr(C)]
pub struct Build {
    state: *const State,
    layout: *const Layout,
    resources: *const Services,
    buffer: *const Buffer,
    next: *mut ListState,
    scene: *mut SceneView,
    hits: *mut Hits,
    base: *const Command,
    base_count: u16,
    in_flash: Option<Flash>,
}

#[repr(C)]
pub struct Labels {
    title: Text,
    qr: Text,
    count: u16,
    popup: u8,
    search: u8,
    save_error: u8,
    strings: [u8; INLINE],
}

#[repr(C)]
pub struct Detach {
    commands: *mut Command,
    labels: *mut Text,
    count: u16,
}

#[repr(C)]
pub struct Capture {
    saved: *mut Labels,
    layout_bytes: *mut u8,
    detach: *const Detach,
    capacity: u16,
    in_flash: Flash,
    value: Text,
    extra: *mut u8,
    extra_size: usize,
    handle: u32,
    clip: *const Command,
    index: u16,
    used: [u16; 3],
    spill: usize,
}

#[repr(C)]
pub struct Replay {
    scene: *mut SceneView,
    saved: *const Labels,
    commands: *const Command,
    recorded: u16,
    rows: u8,
}

#[repr(C)]
pub struct Paint {
    state: *const State,
    scene: *const SceneView,
    visit: u32,
    previous: u32,
    width: i16,
    height: i16,
    top: i16,
    bottom: i16,
    region: Rect,
    bands: u8,
    window: u8,
}

#[repr(C)]
pub union Work {
    build: *const Build,
    capture: *mut Capture,
    detach: *const Detach,
    replay: *const Replay,
    paint: *mut Paint,
}

/// # Safety
/// The tag selects the active, aligned descriptor in Work. All nested loans
/// are valid and disjoint until return. The caller holds the render lock.
/// Build and capture also require the resource lock. Callbacks cannot mutate
/// the visit's commands or rows. Only flash and visit-owned copies may escape.
pub unsafe fn present(step: u8, work: Work) -> u32 {
    let out = unsafe {
        match step {
            0 => work.build.as_ref().and_then(|b| build(b)),
            1 => work.capture.as_mut().and_then(|h| capture(h)),
            2 => work.detach.as_ref().and_then(|d| commit(d)),
            3 => work.replay.as_ref().and_then(|r| replay(r)),
            4 => work.paint.as_mut().and_then(|p| paint(p)),
            _ => None,
        }
    };
    out.unwrap_or(Outcome::Invalid) as u32
}

unsafe fn build(b: &Build) -> Option<Outcome> {
    let buf = unsafe { b.buffer.as_ref()? };
    let modal = !b.base.is_null();
    let mut buffer = Buffer {
        commands: buf.commands,
        hits: buf.hits,
        command_capacity: buf.command_capacity,
        hit_capacity: buf.hit_capacity,
    };
    if modal {
        if b.base_count > LIMIT
            || buf.command_capacity != b.base_count + MODAL
            || buf.commands.is_null()
        {
            return None;
        }
        unsafe {
            ptr::copy_nonoverlapping(b.base, buf.commands, b.base_count.into());
            buffer.commands = buf.commands.add(b.base_count.into());
        }
        buffer.command_capacity = MODAL;
    }
    match unsafe {
        ffi::view(
            b.state,
            b.layout,
            b.resources,
            &buffer,
            b.next,
            b.scene,
            b.hits,
        )
    } {
        1 => {}
        2 if !modal && buf.command_capacity <= LIMIT - 16 => return Some(Outcome::Grow),
        _ => return None,
    }
    if modal {
        let scene = unsafe { &mut *b.scene };
        let r = unsafe { &*b.resources };
        for c in unsafe { slice::from_raw_parts_mut(buffer.commands, scene.command_count.into()) } {
            if c.kind == Kind::TextHandle as u8 {
                let value = unsafe { r.text?(r.context, c.resource) };
                if value.is_null() || unsafe { b.in_flash?(value) } == 0 {
                    return None;
                }
                c.resource = value as usize as u32;
            } else if c.resource == FOOTER {
                c.resource = MODAL_FOOTER;
            }
        }
        scene.commands = buf.commands;
        scene.command_count += b.base_count;
    }
    Some(Outcome::Ready)
}

unsafe fn paint(p: &mut Paint) -> Option<Outcome> {
    let state = unsafe { &*p.state };
    let scene = unsafe { &*p.scene };
    let download = state.mode == DOWNLOADING;
    if !download {
        p.visit = 0;
    }
    p.region = Rect::default();
    let window = if p.bands != 0 {
        p.window != 0 && download
    } else {
        p.visit != 0 && p.visit == p.previous
    };
    if window {
        p.region = Rect {
            x: 0,
            y: p.top,
            w: p.width,
            h: p.height.wrapping_sub(p.top).wrapping_sub(p.bottom),
        };
    }
    if p.bands == 0 {
        return Some(Outcome::Buffer);
    }
    if state.popup != 0 {
        return None;
    }
    if state.save_error == 0 {
        return Some(Outcome::Bands);
    }
    let last = scene.command_count.checked_sub(1)?;
    (state.kind == EDITOR && unsafe { (*scene.commands.add(last.into())).resource } == FOOTER)
        .then_some(Outcome::SaveError)
}

impl Capture {
    // A measuring pass has no overflow allocation yet. Leave its missing
    // slots null so they cannot participate in deduplication until retry.
    unsafe fn copy(&mut self, d: &Detach, bytes: &[u8], clip: Option<&Command>) -> Option<Text> {
        let n = bytes.len();
        let blocks = [
            (
                unsafe { ptr::addr_of_mut!((*self.saved).strings) }.cast(),
                INLINE,
            ),
            (self.layout_bytes, size_of::<Layout>()),
            (
                unsafe { d.commands.add(d.count.into()) }.cast(),
                usize::from(self.capacity - d.count) * size_of::<Command>(),
            ),
        ];
        for ((base, len), used) in blocks.into_iter().zip(&mut self.used) {
            let offset = usize::from(*used);
            if n <= len.checked_sub(offset)? {
                let dst = unsafe { base.add(offset) };
                unsafe {
                    ptr::copy_nonoverlapping(bytes.as_ptr(), dst, n);
                }
                *used += n as u16;
                return Some(dst.cast());
            }
        }
        if let Some(command) = clip {
            self.clip = command;
            return Some(ptr::null());
        }
        let start = self.spill;
        self.spill = start.checked_add(n)?;
        if self.extra.is_null() {
            return Some(ptr::null());
        }
        if self.spill > self.extra_size {
            return None;
        }
        let dst = unsafe { self.extra.add(start) };
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), dst, n);
        }
        Some(dst.cast())
    }
}

// index is one past the requested command, or zero for the title. Consume
// each loan before asking the adapter for another. In particular, return
// to native code before invoking the renderer's single-line preparation.
#[inline(never)]
unsafe fn capture(h: &mut Capture) -> Option<Outcome> {
    let d = unsafe { &*h.detach };
    if d.count > h.capacity || h.capacity > LIMIT || h.index > d.count {
        return None;
    }
    let commands = unsafe { slice::from_raw_parts(d.commands, d.count.into()) };
    let labels = unsafe { slice::from_raw_parts_mut(d.labels, d.count.into()) };
    let value = core::mem::replace(&mut h.value, ptr::null());
    if value.is_null() {
        return None;
    }
    let index = usize::from(h.index);
    let clipped = !h.clip.is_null();
    h.clip = ptr::null();
    let current = commands[..index].last();
    let slot = if !clipped && unsafe { (h.in_flash)(value) } != 0 {
        value
    } else {
        let text = unsafe { CStr::from_ptr(value) };
        let prior = &labels[..index.saturating_sub(1)];
        let duplicate = if clipped {
            None
        } else {
            prior
                .iter()
                .copied()
                .find(|&p| !p.is_null() && unsafe { CStr::from_ptr(p) } == text)
        };
        if let Some(p) = duplicate {
            p
        } else {
            let clip = current
                .filter(|c| !clipped && c.kind == Kind::TextHandle as u8 && c.max_lines == 1);
            let copy = unsafe { h.copy(d, text.to_bytes_with_nul(), clip)? };
            if !h.clip.is_null() {
                return Some(Outcome::Clip);
            }
            copy
        }
    };
    if index == 0 {
        unsafe {
            (*h.saved).title = slot;
            (*h.saved).count = d.count;
        }
    } else if commands[index - 1].resource == QR {
        unsafe {
            (*h.saved).qr = slot;
        }
    } else {
        labels[index - 1] = slot;
    }
    for (i, c) in commands.iter().enumerate().skip(index) {
        labels[i] = ptr::null();
        h.handle = if c.kind == Kind::TextHandle as u8 {
            c.resource
        } else if c.resource == QR {
            URL
        } else {
            continue;
        };
        h.index = (i + 1) as u16;
        return Some(Outcome::Label);
    }
    if h.spill != 0 && h.extra.is_null() {
        h.extra_size = h.spill;
        h.index = 0;
        h.spill = 0;
        h.used = [0; 3];
        return Some(Outcome::Spill);
    }
    Some(Outcome::Ready)
}

// Installed bands still read the original handles during display. Detach
// only when the panel has finished, without consulting the model again.
unsafe fn commit(d: &Detach) -> Option<Outcome> {
    for i in 0..usize::from(d.count) {
        let label = unsafe { *d.labels.add(i) };
        if !label.is_null() {
            unsafe {
                (*d.commands.add(i)).resource = label as usize as u32;
            }
        }
    }
    Some(Outcome::Ready)
}

unsafe fn replay(r: &Replay) -> Option<Outcome> {
    let saved = unsafe { &*r.saved };
    let scene = unsafe { &mut *r.scene };
    if saved.popup == 0 {
        if saved.count != r.recorded {
            return None;
        }
        *scene = SceneView {
            commands: r.commands,
            text: ptr::null(),
            interactions: ptr::null(),
            generation: 1,
            command_count: saved.count,
            text_len: 0,
            interaction_count: 0,
            refresh: 0,
            reserved: 0,
        };
    } else if scene.commands.is_null() {
        return Some(Outcome::Popup);
    } else if scene.command_count != r.recorded {
        return None;
    }
    Some(if r.rows != 0 {
        Outcome::Rows
    } else {
        Outcome::Ready
    })
}
