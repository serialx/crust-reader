//! Catalog layout uses the shared settings list painter. Snapshot all row
//! text before installing a replay source, including the masked header lines.
use super::*;
use crate::app::koreader_view::replay::Bands;
use crate::app::{
    epub::{
        manual_sync::paint::{metrics, Use},
        option_popup,
    },
    koreader_view::{self, View},
    settings::NativeHost,
};
use core::{ffi::c_char, mem::MaybeUninit};
use xp_ui::{
    catalog::{
        ffi::{self, DataRow},
        view,
    },
    ffi::{Buffer, SceneView},
    model::ListState,
    runtime::Publication as Published,
    settings::root::Host,
};

const TITLE: u32 = 50;
const HINT: u32 = 51;
pub(super) struct Frame {
    snapshot: State,
    next: ListState,
    hits: Hits,
    rows: [DataRow; 11],
    strings: [Text; 17],
    title: *const c_char,
    banded: bool,
    receipt: [usize; 16],
}
impl Frame {
    pub(super) unsafe fn init(p: *mut Self) {
        (&raw mut (*p).snapshot).write(State::default());
        (&raw mut (*p).next).write(ListState::default());
        (&raw mut (*p).hits).write(Hits::default());
        (&raw mut (*p).rows).write([DataRow::default(); 11]);
        (&raw mut (*p).strings).write(core::array::from_fn(|_| Text::default()));
        (&raw mut (*p).title).write(ptr::null());
        (&raw mut (*p).banded).write(false);
        (&raw mut (*p).receipt).write([0; 16]);
    }
    #[inline(never)]
    unsafe fn populate(&mut self, owner: &Screen) -> Option<()> {
        let host = NativeHost { app: owner.app };
        let tr = |id| host.translate(id).as_ptr();
        let state = &self.snapshot;
        self.rows.fill(DataRow::default());
        if state.kind == EDITOR {
            self.title = tr(if state.new_server != 0 {
                STR_ADD_SERVER
            } else {
                STR_OPDS_BROWSER
            });
            for (i, &id) in editor::LABELS.iter().enumerate() {
                let value = (&*owner.editor.get()).prefill(i, true)?;
                self.rows[i].label = tr(id);
                self.rows[i].value = if value.is_empty() {
                    tr(STR_NOT_SET)
                } else {
                    value.wire().data.cast()
                };
                self.strings[i] = value;
            }
            self.rows[6].label = tr(STR_DELETE_SERVER);
        } else {
            self.title = tr(STR_OPDS_SERVERS);
            let n = servers::xp_servers_count();
            for i in 0..n {
                let row = &mut self.rows[i];
                for f in 0..2 {
                    let field = servers::xp_servers_field(i, f);
                    let text = &mut self.strings[2 * i + f as usize];
                    text.assign(core::slice::from_raw_parts(field.data, field.len))
                        .ok()?;
                    let p = text.wire().data.cast();
                    if f == 0 {
                        if !text.is_empty() {
                            row.label = p
                        }
                    } else if row.label.is_null() {
                        row.label = p
                    } else {
                        row.subtitle = p
                    }
                }
            }
            self.rows[n].label = tr(STR_ADD_SERVER);
            if state.picker == 0 {
                self.rows[n + 1].label = tr(STR_OPDS_DOWNLOAD_FOLDER);
                let folder = CStr::from_ptr(servers::xp_servers_folder().cast());
                self.rows[n + 1].subtitle = if folder.is_empty() {
                    tr(STR_OPDS_SD_ROOT)
                } else {
                    // Settings may change while a popup replays this list.
                    let saved = &mut self.strings[16];
                    saved.assign(folder.to_bytes()).ok()?;
                    saved.wire().data.cast()
                };
                self.rows[n + 2].label = tr(STR_OPDS_FILENAME_FORMAT);
                self.rows[n + 2].subtitle = tr(*FORMATS
                    .get(*servers::xp_servers_format() as usize)
                    .unwrap_or(&FORMATS[0]));
            }
        }
        Some(())
    }
}
unsafe extern "C" fn text(raw: Raw, id: u32) -> *const c_char {
    let owner = &*raw.cast::<Screen>();
    let frame = &*owner.frame.get();
    match id {
        HINT | view::URL_HINT => owner
            .app
            .resources
            .translate(STR_CALIBRE_URL_HINT)
            .data
            .cast(),
        TITLE => frame.title,
        0..=43 => {
            let r = &frame.rows[id as usize / 4];
            match id % 4 {
                0 => r.label,
                1 => r.subtitle,
                _ => r.value,
            }
        }
        _ => ptr::null(),
    }
}
unsafe extern "C" fn row(raw: Raw, i: u16, out: *mut DataRow) -> u8 {
    let frame = (*raw.cast::<Screen>()).frame.get();
    out.write((*frame).rows[i as usize]);
    1
}
fn host() -> NativeHost {
    NativeHost {
        app: app().unwrap(),
    }
}
unsafe extern "C" fn width(_: Raw, s: *const c_char, f: i32, b: u8) -> i32 {
    host().width(CStr::from_ptr(s), f, b)
}
unsafe extern "C" fn height(_: Raw, s: *const c_char, f: i32, b: u8, n: u8, w: i16) -> i32 {
    host().height(CStr::from_ptr(s), f, b, n, w)
}
unsafe extern "C" fn line(_: Raw, f: i32) -> i32 {
    host().line(f)
}
unsafe extern "C" fn publish(raw: Raw, scene: *const SceneView) {
    let owner = &*raw.cast::<Screen>();
    let frame = &*owner.frame.get();
    // The first FAST refresh shows the error while hit routing stays closed.
    if frame.snapshot.save_error != 0 {
        // No row guard spans the first transfer. The installed scene owns
        // its labels and remains protected by the render token.
        owner.model.with(|m| m.ready = false);
        owner.release();
        if frame.banded {
            (owner.app.resources.refresh)((*scene).refresh);
        } else {
            owner
                .app
                .resources
                .popup_draw(owner.app.resources.translate(STR_ERROR_GENERAL_FAILURE));
        }
        core::mem::forget(owner.lock());
    }
    if !owner.model.with(|m| {
        m.ready = driver::publish(&mut m.state, &mut m.gate, &frame.snapshot, &frame.next)
            == Published::Current;
        if m.ready {
            m.hits = frame.hits
        }
        m.ready
    }) {
        owner.app.request(false)
    }
    owner.release();
}
impl Screen {
    pub(super) fn draw(&self) -> bool {
        unsafe {
            if !self.popup.is_null() && (self.app.epub.popup_active)(self.popup) != 0 {
                option_popup::popup(
                    self.app.resources,
                    self.popup,
                    (XP_READER_SYNC.source)(self.raw()),
                );
                return true;
            }
            let guard = self.lock();
            (XP_READER_SYNC.forget)(self.raw());
            let active = (XP_READER_SYNC.bands)() && (*self.commands.get()).capacity() != 0;
            let mut binding = Bands::new(
                self.raw(),
                xp_catalog_replay,
                (*self.commands.get()).capacity(),
                (&raw mut (*self.frame.get()).receipt).cast(),
                false,
            );
            let bands = binding.raw();
            if !metrics(self.app, active, || {
                self.build(if active { bands } else { ptr::null_mut() })
            }) {
                self.model.with(|m| {
                    m.ready = false;
                    driver::reject(
                        &mut m.state,
                        &mut m.gate,
                        active && cfg!(feature = "band-only"),
                    )
                });
                return false;
            }
            // Successful presentation ran publish before calling refresh.
            core::mem::forget(guard);
            true
        }
    }
    #[inline(never)]
    unsafe fn build(&self, bands: Raw) -> bool {
        let p = self.frame.get();
        (*p).banded = !bands.is_null();
        (*p).snapshot = self.model.with(|m| m.state);
        if (*p).populate(self).is_none() {
            return false;
        }
        if self.model.with(|m| matches!(m.failure, Failure::Action)) {
            (*p).title = host().translate(STR_MEMORY_ERROR).as_ptr();
        }
        let mut l = Default::default();
        host().layout(&mut l);
        let layout = view::Layout {
            list: l.list,
            safe: l.safe,
            small_font: l.small_font,
            top_padding: l.top_padding,
            header_height: l.header_height,
            hints_height: l.hints_height,
            spacing: l.spacing,
            tab_height: l.tab_height,
            side_padding: if (*p).snapshot.kind == EDITOR {
                let mut theme = MaybeUninit::uninit();
                (self.app.resources.theme_snapshot)(theme.as_mut_ptr(), ptr::null_mut());
                theme.assume_init().header_side
            } else {
                l.side_padding
            },
            touch: l.touch,
            ..Default::default()
        };
        let services = ffi::Services {
            context: self.raw(),
            row: Some(row),
            text: Some(text),
            width: Some(width),
            height: Some(height),
            line: Some(line),
            count: Self::count(&(*p).snapshot, servers::xp_servers_count() as u16),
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
                command_capacity: capacity,
                hits: ptr::null_mut(),
                hit_capacity: 0,
            };
            match ffi::view(
                &(*p).snapshot,
                &layout,
                &services,
                &buf,
                &mut (*p).next,
                &mut scene,
                &mut (*p).hits,
            ) {
                1 => break,
                2 if arena.reserve(capacity + 16) => {}
                _ => return false,
            }
        }
        for c in &mut arena.slice()[..scene.command_count as usize] {
            match c.resource {
                view::HEADER => {
                    c.resource = 1;
                    c.font = 128 + TITLE as i32
                }
                view::FOOTER => {
                    c.resource = 2;
                    c.font = if (*p).snapshot.save_error != 0 { 4 } else { 1 }
                }
                view::URL_HINT => c.resource = 128 + HINT,
                1..=44 => c.resource += 127,
                _ => {}
            }
        }
        Bands::record(bands, &scene, arena.capacity());
        self.present(bands, &scene, false)
    }
    unsafe fn present(&self, bands: Raw, scene: &SceneView, replaying: bool) -> bool {
        Bands::save_error(bands, (*self.frame.get()).snapshot.save_error != 0);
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
#[no_mangle]
unsafe extern "C" fn xp_catalog_replay(
    raw: Raw,
    take: Use,
    context: Raw,
    rows: Raw,
    repeat: bool,
) -> bool {
    let live = (XP_READER_SYNC.source)(raw);
    if !Bands::matches(live, raw, xp_catalog_replay) {
        return false;
    }
    let owner = &*raw.cast::<Screen>();
    let arena = &*owner.commands.get();
    let mut binding = Bands::new(
        raw,
        xp_catalog_replay,
        arena.capacity(),
        ptr::null_mut(),
        false,
    );
    let Some(count) = binding.borrow(live, take, context, rows, repeat) else {
        return false;
    };
    let bands = binding.raw();
    metrics(owner.app, !(repeat && !rows.is_null()), || {
        let mut scene: SceneView = core::mem::zeroed();
        scene.commands = arena.pointer();
        scene.command_count = count;
        scene.generation = 1;
        let recorded = owner.present(bands, &scene, true);
        binding.lend(recorded)
    })
}
