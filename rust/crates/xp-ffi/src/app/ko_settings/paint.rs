use super::super::{
    epub::{
        manual_sync::{
            paint::{metrics, Use},
            XP_READER_SYNC,
        },
        option_popup,
    },
    koreader_view::{self, View},
};
use super::*;
use core::{
    ffi::{c_char, CStr},
    mem::MaybeUninit,
};
use xp_ui::{
    ffi::{Buffer, SceneView},
    runtime::Publication,
    settings::{protocol, view},
};

type Io = *mut c_void;
pub(super) struct Frame {
    snapshot: ListState,
    next: ListState,
    hits: hits::Layout,
    layout: view::Layout,
    rows: [list::DataRow; 13],
    strings: [Text; 5],
}
impl Frame {
    pub(super) unsafe fn init(p: *mut Self) {
        // Only the five strings need non-POD initialization.
        ptr::addr_of_mut!((*p).snapshot).write(ListState::new(0));
        ptr::addr_of_mut!((*p).next).write(ListState::new(0));
        ptr::addr_of_mut!((*p).hits).write_bytes(0, 1);
        ptr::addr_of_mut!((*p).layout).write_bytes(0, 1);
        ptr::addr_of_mut!((*p).rows).write_bytes(0, 1);
        let strings = ptr::addr_of_mut!((*p).strings).cast::<Text>();
        for i in 0..5 {
            strings.add(i).write(Text::default())
        }
    }
    #[inline(never)]
    unsafe fn rows(&mut self, app: &'static App) -> bool {
        let host = NativeHost { app };
        let tr = |id| host.translate(id).as_ptr();
        let unset = tr(STR_NOT_SET);
        let user = store::text(f::USERNAME);
        let password = store::text(f::PASSWORD);
        let url = store::text(f::SERVER_URL);
        let [name, address, first, second, missing] = &mut self.strings;
        if name.assign_parts(&[user]).is_err()
            || !header(4, true, first)
            || !header(5, true, second)
        {
            return false;
        }
        let address_ok = if url.is_empty() {
            address.assign_parts(&[
                host.translate(STR_DEFAULT_VALUE).to_bytes(),
                b": ",
                credentials::DEFAULT
                    .strip_prefix(b"https://")
                    .unwrap_or(credentials::DEFAULT),
            ])
        } else {
            address.assign_parts(&[url])
        };
        if address_ok.is_err() {
            return false;
        }
        let sign = if user.is_empty() || password.is_empty() {
            if missing
                .assign_parts(&[
                    b"[",
                    host.translate(STR_SET_CREDENTIALS_FIRST).to_bytes(),
                    b"]",
                ])
                .is_err()
            {
                return false;
            }
            missing.wire().data.cast()
        } else {
            ptr::null()
        };
        let shown = |s: &Text| {
            if s.bytes().is_empty() {
                unset
            } else {
                s.wire().data.cast()
            }
        };
        for (i, row) in self.rows.iter_mut().enumerate() {
            row.label = tr(LABELS[i]);
            row.enabled = 1;
            row.value = match i {
                0 => shown(name),
                1 => {
                    if password.is_empty() {
                        unset
                    } else {
                        c"******".as_ptr()
                    }
                }
                2 => shown(address),
                3 => tr(TYPES[usize::from(store::number(f::SERVER_TYPE).min(2))]),
                4 => shown(first),
                5 => shown(second),
                6 => tr(if store::number(f::MATCH_METHOD) == 0 {
                    STR_FILENAME
                } else {
                    STR_BINARY
                }),
                8 => tr(if store::number(f::BEHAVIOR) == 1 {
                    STR_SMART_SYNC
                } else {
                    STR_ASK_EVERY_TIME
                }),
                7 | 9 | 10 => {
                    row.toggle = 1;
                    row.checked = store::number(OPTIONS[i - 6]);
                    ptr::null()
                }
                _ => sign,
            };
        }
        true
    }
}
unsafe fn host(raw: Io) -> NativeHost {
    NativeHost {
        app: (*raw.cast::<Editor>()).app,
    }
}
unsafe extern "C" fn row(raw: Io, i: u16, out: *mut list::DataRow) -> u8 {
    let entries = &*ptr::addr_of!((*(*raw.cast::<Editor>()).frame.get()).rows);
    let Some(data) = entries.get(usize::from(i)) else {
        return 0;
    };
    out.write(*data);
    1
}
unsafe extern "C" fn width(raw: Io, s: *const c_char, font: i32, style: u8) -> i32 {
    host(raw).width(CStr::from_ptr(s), font, style)
}
unsafe extern "C" fn height(raw: Io, s: *const c_char, font: i32, style: u8, n: u8, w: i16) -> i32 {
    host(raw).height(CStr::from_ptr(s), font, style, n, w)
}
unsafe extern "C" fn line(raw: Io, font: i32) -> i32 {
    host(raw).line(font)
}
unsafe extern "C" fn text(raw: Io, id: u32) -> *const c_char {
    let frame = &*(*raw.cast::<Editor>()).frame.get();
    let Some(row) = frame.rows.get((id / 4) as usize) else {
        return ptr::null();
    };
    match id % 4 {
        0 => row.label,
        2 => row.value,
        _ => ptr::null(),
    }
}
unsafe extern "C" fn publish(raw: Io, _: *const SceneView) {
    let owner = &*raw.cast::<Editor>();
    let frame = &*owner.frame.get();
    let current = owner.model.with(|m| {
        m.ready = m
            .gate
            .publish(m.state.navigation_revision == frame.snapshot.navigation_revision)
            == Publication::Current;
        if m.ready {
            m.state.publish(&frame.next, frame.snapshot.pending_scroll);
            m.hits = frame.hits
        }
        m.ready
    });
    if !current {
        owner.app.request(false)
    }
}
impl Editor {
    #[inline(never)]
    pub(in crate::app) fn render(&self) {
        unsafe {
            if !self.model.with(|m| m.discard || m.gate.failed())
                && (self.app.epub.popup_active)(self.popup) != 0
            {
                option_popup::popup(
                    self.app.resources,
                    self.popup,
                    (XP_READER_SYNC.source)(self.raw()),
                );
                return;
            }
            (XP_READER_SYNC.forget)(self.raw());
            let mut slot = MaybeUninit::<[usize; 10]>::uninit();
            let bands = slot.as_mut_ptr().cast();
            let active = (XP_READER_SYNC.bands)(
                bands,
                self.raw(),
                replay,
                self.raw(),
                None,
                ptr::null_mut(),
                ptr::null_mut(),
                false,
                (*self.commands.get()).capacity(),
                true,
            ) != 0;
            if !metrics(self.app, active, || {
                self.build(if active { bands } else { ptr::null_mut() })
            }) {
                self.model.with(|m| {
                    if active && cfg!(feature = "band-only") {
                        m.gate.reject_until_input()
                    } else {
                        m.gate.reject()
                    }
                    m.ready = false;
                    m.discard = true;
                    m.state.active = -1;
                    m.state.pending_scroll = 0;
                    m.state.last_repeat = 0;
                    m.state.navigation_revision = m.state.navigation_revision.wrapping_add(1);
                });
            }
        }
    }
    #[inline(never)]
    unsafe fn build(&self, bands: Io) -> bool {
        let frame = self.frame.get();
        (*frame).snapshot = self.model.with(|m| m.state);
        if !(*frame).rows(self.app) {
            return false;
        }
        let layout = &mut (*frame).layout;
        NativeHost { app: self.app }.layout(layout);
        layout.kind = protocol::SECTION;
        layout.flags = protocol::SMALL_LABELS_ON_TOUCH;
        let services = list::Services {
            context: self.raw(),
            row: Some(row),
            width: Some(width),
            height: Some(height),
            line: Some(line),
            count: 13,
            reserved: 0,
        };
        let arena = &mut *self.commands.get();
        let mut scene: SceneView = core::mem::zeroed();
        loop {
            let capacity = arena.capacity();
            if !arena.reserve(capacity) {
                return false;
            }
            let buf = Buffer {
                commands: arena.pointer(),
                hits: ptr::null_mut(),
                command_capacity: capacity,
                hit_capacity: 0,
            };
            match list::view(
                &(*frame).snapshot,
                layout,
                &services,
                &buf,
                &mut (*frame).next,
                &mut scene,
                &mut (*frame).hits,
            ) {
                1 => break,
                2 if arena.reserve(capacity + 16) => {
                    if !bands.is_null() {
                        (XP_READER_SYNC.bands)(
                            bands,
                            self.raw(),
                            replay,
                            self.raw(),
                            None,
                            ptr::null_mut(),
                            ptr::null_mut(),
                            false,
                            arena.capacity(),
                            true,
                        );
                    }
                }
                _ => return false,
            }
        }
        // Map list handles once. The same command bank is used for X3 replay.
        for c in &mut arena.slice()[..usize::from(scene.command_count)] {
            match c.resource {
                view::HEADER => {
                    c.resource = 1;
                    c.font = 80
                }
                view::FOOTER => {
                    c.resource = 2;
                    c.font = 1
                }
                1..=52 => c.resource += 127,
                _ => {}
            }
        }
        self.present(bands, &scene, false)
    }
    unsafe fn present(&self, bands: Io, scene: &SceneView, replaying: bool) -> bool {
        let view = View {
            owner: self.raw(),
            text,
            publish,
            icons: [ptr::null(); 2],
            bands,
            language: (self.app.resources.language)(),
        };
        koreader_view::paint::present(&view, scene, replaying)
    }
}
unsafe extern "C" fn replay(raw: Io, take: Use, context: Io, rows: Io, repeat: bool) -> bool {
    let owner = &*raw.cast::<Editor>();
    let mut slot = MaybeUninit::<[usize; 10]>::uninit();
    let bands = slot.as_mut_ptr().cast();
    let arena = &*owner.commands.get();
    let count = (XP_READER_SYNC.bands)(
        bands,
        raw,
        replay,
        ptr::null_mut(),
        take,
        context,
        rows,
        repeat,
        arena.capacity(),
        true,
    );
    if count == 0 {
        return false;
    }
    metrics(owner.app, !(repeat && !rows.is_null()), || {
        let mut scene: SceneView = core::mem::zeroed();
        scene.commands = arena.pointer();
        scene.command_count = count;
        scene.generation = 1;
        owner.present(bands, &scene, true)
    })
}
