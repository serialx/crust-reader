//! Sync settings. Input owns the pending keyboard row. Rendering snapshots
//! mutable strings under the render lock before publishing a replayable list.
mod paint;
use super::{
    abi,
    epub::manual_sync,
    keyboard,
    resources::Text,
    settings::{NativeHost, NativeMemory},
    stable_owner::allocate,
    App, ModelCell, Owner, Services, Transition,
};
use crate::settings::sync::editor as store;
use core::{
    cell::{Cell, UnsafeCell},
    ffi::c_void,
    ptr,
};
use xp_core::{
    i18n::ids::*,
    sync::{credentials, json::store_field as f},
};
use xp_ui::{
    koreader::abi as ko,
    model::{self, EffectKind, Input, ListState},
    runtime::SceneGate,
    settings::{
        hits,
        root::{Commands, Host},
        settings_ffi as list,
    },
};

const LABELS: [u16; 13] = [
    STR_USERNAME,
    STR_PASSWORD,
    STR_SYNC_SERVER_URL,
    STR_SERVER_TYPE,
    STR_CUSTOM_HEADER_1,
    STR_CUSTOM_HEADER_2,
    STR_DOCUMENT_MATCHING,
    STR_SEND_METADATA,
    STR_SYNC_BEHAVIOR,
    STR_SYNC_CLIPPINGS,
    STR_SYNC_ON_SLEEP,
    STR_SIGN_UP,
    STR_AUTHENTICATE,
];
const TYPES: [u16; 3] = [STR_CROSSPOINT, STR_KOSYNC_SERVER, STR_OTHER];
const OPTIONS: [u32; 5] = [
    f::MATCH_METHOD,
    f::SEND_METADATA,
    f::BEHAVIOR,
    f::SYNC_CLIPPINGS,
    f::SYNC_ON_SLEEP,
];
struct Model {
    state: ListState,
    hits: hits::Layout,
    gate: SceneGate,
    ready: bool,
    discard: bool,
    memory_row: Option<u8>,
}
pub(super) struct Editor {
    app: &'static App,
    popup: *mut c_void,
    editing: Cell<u8>,
    model: ModelCell<Model>,
    frame: UnsafeCell<paint::Frame>,
    commands: UnsafeCell<Commands<NativeMemory>>,
}
impl Drop for Editor {
    fn drop(&mut self) {
        unsafe { (self.app.epub.popup_close)(self.popup) }
    }
}
#[inline(never)]
pub(super) fn push(app: &'static App) -> bool {
    let Some(owner) = create(app) else {
        return false;
    };
    app.input.borrow_mut().reset();
    app.navigation
        .queue(Transition::Push(Owner::KoSettings(owner.into())));
    true
}
fn create(app: &'static App) -> Option<super::alloc::boxed::Box<Editor>> {
    unsafe {
        let popup = (app.epub.popup_open)();
        if popup.is_null() {
            return None;
        }
        let Some(owner) = allocate(|p: *mut Editor| {
            ptr::addr_of_mut!((*p).app).write(app);
            ptr::addr_of_mut!((*p).popup).write(popup);
            ptr::addr_of_mut!((*p).editing).write(Cell::new(u8::MAX));
            ptr::addr_of_mut!((*p).model).write(ModelCell::new(
                Model {
                    state: ListState::new(0),
                    hits: hits::Layout::default(),
                    gate: SceneGate::default(),
                    ready: false,
                    discard: false,
                    memory_row: None,
                },
                app.runtime,
            ));
            ptr::addr_of_mut!((*p).commands).write(UnsafeCell::new(Commands::new()));
            paint::Frame::init(ptr::addr_of_mut!((*p).frame).cast());
        }) else {
            (app.epub.popup_close)(popup);
            return None;
        };
        Some(owner)
    }
}

#[cfg(all(feature = "chapter-test", not(crust_shipping)))]
#[no_mangle]
unsafe extern "C" fn xp_test_ko_edit(
    row: u8,
    value: abi::Text,
    cancelled: bool,
    rejected: bool,
) -> bool {
    let Some(owner) = create(super::app().unwrap()) else {
        return false;
    };
    if rejected {
        owner.model.with(|m| m.gate.reject())
    }
    match row {
        0..=2 | 4 | 5 => {
            owner.editing.set(row);
            owner.returned(if cancelled { None } else { value.bytes() });
        }
        3 => choose(owner.raw(), 1),
        _ => owner.activate(row),
    }
    true
}

fn header(row: u8, mask: bool, out: &mut Text) -> bool {
    let field = if row == 4 {
        f::HEADER0_NAME
    } else {
        f::HEADER1_NAME
    };
    let (name, value) = unsafe { (store::text(field), store::text(field + 1)) };
    if name.is_empty() || value.is_empty() {
        return out.assign_parts(&[name]).is_ok();
    }
    out.assign_parts(&[name, b": ", if mask { b"******" } else { value }])
        .is_ok()
}
impl Editor {
    fn raw(&self) -> *mut c_void {
        ptr::from_ref(self).cast_mut().cast()
    }
    fn failed(&self) -> bool {
        self.model.with(|m| m.gate.failed())
    }
    fn back(&self) {
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Pop)
    }
    pub(super) fn facts(&self) -> abi::LegacyFacts {
        abi::LegacyFacts {
            kind: u8::MAX,
            reader: 0,
            remote_input: 0,
            prevent_sleep: 0,
            exclusive_storage: 0,
            skip_delay: 0,
            input_over_page: 0,
        }
    }
    // Keep the list allocation and activity log off other screens' entry stacks.
    #[inline(never)]
    pub(super) fn enter(&self) {
        unsafe {
            self.app.epub.log_line(
                0,
                abi::Text::from_bytes(b"ACT"),
                abi::Text::from_bytes(b"Entering activity: KOReaderSettings"),
            );
            if !(*self.commands.get()).reserve(48) {
                return self.back();
            }
        }
        self.app.request(false)
    }
    pub(super) fn exit(&self) {
        unsafe {
            (manual_sync::XP_READER_SYNC.forget)(self.raw());
            self.app.epub.log_line(
                0,
                abi::Text::from_bytes(b"ACT"),
                abi::Text::from_bytes(b"Exiting activity: KOReaderSettings"),
            );
        }
    }
    #[inline(never)]
    pub(super) fn input(&self, mut input: Input) {
        let leaves = self.app.epub;
        if self.model.with(|m| core::mem::take(&mut m.discard)) {
            let active = unsafe { (leaves.popup_active)(self.popup) };
            unsafe { (leaves.popup_dismiss)(self.popup) };
            self.app.request(false);
            if active != 0 {
                return;
            }
        } else if !self.failed() {
            // SAFETY: Creation rejects null. The editor owns this popup until Drop.
            let out = unsafe { leaves.popup_input(core::ptr::NonNull::new_unchecked(self.popup)) };
            if out.changed != 0 {
                self.app.request(false)
            }
            if out.consumed != 0 {
                return;
            }
        }
        let (admission, failed) = self.model.with(|m| (m.gate.input(&input), m.gate.failed()));
        if admission.retry {
            self.app.request(false);
        }
        if failed && input.released & model::BACK != 0 {
            return self.back();
        }
        if admission.consume {
            return;
        }
        let Some(effect) = self.model.with(|m| {
            if m.gate.failed() || !m.state.interest(input.now_ms).due(&input) {
                return None;
            }
            if m.ready && input.touch_flags != 0 {
                if let Some(hit) = m.hits.hit(input.touch_x, input.touch_y) {
                    input.action = hit.action;
                    input.value = hit.value;
                }
            }
            Some(list::update(Some(&mut m.state), Some(&input), 13))
        }) else {
            return;
        };
        if self.failed() {
            return self.app.request(false);
        }
        if effect.invalidate != 0 {
            self.app.request(false)
        }
        if effect.kind == EffectKind::Cancel as u8 {
            return self.back();
        }
        if effect.kind == EffectKind::Activate as u8 && !self.failed() {
            if input.action != 0 && input.touch_flags & model::TOUCH_RELEASED != 0 {
                unsafe { (self.app.runtime.touch_feedback)(0) }
            }
            self.activate(effect.value as u8);
        }
    }
    fn save_option(&self, field: u32, value: u8) {
        {
            let _guard = self.app.render_lock();
            if self.failed() {
                return;
            }
            store::set(field, value, &[]);
        }
        store::save();
    }
    #[inline(never)]
    fn activate(&self, row: u8) {
        if unsafe { (self.app.epub.popup_active)(self.popup) } != 0 {
            return;
        }
        self.model.with(|m| m.memory_row = None);
        let field = OPTIONS.get(row.wrapping_sub(6) as usize).copied();
        let effect = ko::edit(row, field.map_or(0, store::number), unsafe {
            (self.app.epub.has_sync_credentials)()
        });
        match effect.kind {
            4 => self.keyboard(row),
            5 => unsafe {
                (self.app.epub.popup_show)(
                    self.popup,
                    self.app.resources.translate(STR_SERVER_TYPE),
                    abi::Text::from_bytes(b""),
                    3,
                    store::number(f::SERVER_TYPE).into(),
                    label,
                    self.raw(),
                    choose,
                    self.raw(),
                );
                self.app.request(false);
            },
            6 => {
                if let Some(field) = field {
                    self.save_option(field, effect.value as u8);
                    self.app.request(false)
                }
            }
            7 => {
                if !manual_sync::push(effect.value != 0) {
                    self.memory_error(row);
                }
            }
            _ => {}
        }
    }
    #[inline(never)]
    pub(super) fn failed_push(&self) {
        self.editing.set(u8::MAX);
        let row = self.model.with(|m| m.state.selected);
        if (0..LABELS.len() as i32).contains(&row) {
            self.memory_error(row as u8);
        }
    }
    fn memory_error(&self, row: u8) {
        self.model.with(|m| m.memory_row = Some(row));
        self.app.request(false);
    }
    #[inline(never)]
    fn keyboard(&self, row: u8) {
        let mut line = Text::default();
        let (title, initial, maximum, input_type) = unsafe {
            match row {
                0 => (STR_KOREADER_USERNAME, store::text(f::USERNAME), 64, 0),
                1 => (STR_KOREADER_PASSWORD, store::text(f::PASSWORD), 64, 1),
                2 => {
                    let url = store::text(f::SERVER_URL);
                    (
                        STR_SYNC_SERVER_URL,
                        if url.is_empty() {
                            &b"https://"[..]
                        } else {
                            url
                        },
                        128,
                        2,
                    )
                }
                4 | 5 => {
                    if !header(row, false, &mut line) {
                        return self.memory_error(row);
                    }
                    (LABELS[row as usize], line.bytes(), 160, 0)
                }
                _ => return,
            }
        };
        if keyboard::launch(&abi::KeyboardLaunch {
            title: unsafe { self.app.resources.translate(title) },
            initial: abi::Text::from_bytes(initial),
            maximum,
            input_type,
        }) {
            self.editing.set(row)
        } else {
            self.memory_error(row)
        }
    }
    #[inline(never)]
    pub(super) fn returned(&self, result: Option<&[u8]>) {
        let row = self.editing.replace(u8::MAX);
        let Some(value) = result else { return };
        {
            let _guard = self.app.render_lock();
            if self.failed() {
                return;
            }
            match row {
                0 => store::set(f::USERNAME, 0, value),
                1 => store::set(f::PASSWORD, 0, value),
                2 => store::set(
                    f::SERVER_URL,
                    0,
                    if unsafe { ko::url_empty(value.as_ptr(), value.len() as u32) } != 0 {
                        &[]
                    } else {
                        value
                    },
                ),
                4 | 5 => {
                    let field = if row == 4 {
                        f::HEADER0_NAME
                    } else {
                        f::HEADER1_NAME
                    };
                    let (name, value) = crate::http_transfer::url::header_parts(value);
                    store::set(field, 0, name);
                    store::set(field + 1, 0, value);
                }
                _ => return,
            }
        }
        store::save();
    }
}
unsafe extern "C" fn label(raw: *mut c_void, i: u32, sink: abi::TextSink, ctx: *mut c_void) -> u8 {
    let Some(&id) = TYPES.get(i as usize) else {
        return 0;
    };
    sink(ctx, (*raw.cast::<Editor>()).app.resources.translate(id))
}
unsafe extern "C" fn choose(raw: *mut c_void, i: i32) {
    if (0..3).contains(&i) && i != i32::from(store::number(f::SERVER_TYPE)) {
        (*raw.cast::<Editor>()).save_option(f::SERVER_TYPE, i as u8)
    }
}
