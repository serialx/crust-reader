#![allow(unsafe_code)]
//! One visit, shared by the reader and Settings.
extern crate alloc;
use super::commands::Commands;
use crate::app::{
    self, abi,
    resources::Text,
    stable_owner::{allocate, StableOwner},
    sync::ModelCell,
};
use alloc::vec::Vec;
use core::{
    cell::{Cell, UnsafeCell},
    ffi::{c_void, CStr},
    mem::MaybeUninit,
    ptr::{self, NonNull},
};
use xp_core::i18n::ids;
use xp_ui::{
    app::Services,
    model::{EffectKind, Input, BACK, TOUCH_RELEASED},
    reader_chrome::hits::Layout as Hits,
    runtime::SceneGate,
    text_settings::{self as policy, view::Layout, Edit, State, Values},
};
mod view;

fn app() -> &'static app::App {
    app::app().unwrap()
}

#[repr(u8)]
enum Operation {
    Construct,
    Release,
    Layout = 3,
    #[cfg(not(feature = "band-only"))]
    Paint = 4,
    #[cfg(feature = "vector-fonts")]
    VectorFont = 5,
}

use crust_app::settings::{
    store::values::{at, Field},
    Settings,
};

// In xp_ui::text_settings field order. The firmware checks these offsets
// against CrossPointSettings in SettingsBoard.cpp.
const TEXT_FIELDS: [Field; 11] = [
    at::lineSpacing,
    at::wordSpacing,
    at::characterSpacing,
    at::extraParagraphSpacing,
    at::paragraphIndentSpaces,
    at::paragraphAlignment,
    at::screenMargin,
    at::focusReadingEnabled,
    at::hyphenationEnabled,
    at::embeddedStyle,
    at::textAntiAliasing,
];

struct Fields(Settings<'static>);
impl Fields {
    fn sample(&self) -> Values {
        Values {
            fields: TEXT_FIELDS.map(|at| self.0.get(at)),
        }
    }
    fn family<'a>(&self, buf: &'a mut [u8; 32]) -> &'a [u8] {
        self.0.copy_name(at::sdFontFamilyName, buf);
        crust_app::settings::store::values::text(buf)
    }
    fn commit(&self, edit: Edit, selected: u8) {
        match edit.kind {
            policy::FAMILY | policy::SIZE => {}
            policy::PUBLISHER => self.0.set(at::publisherFonts, selected),
            policy::SAVE => self
                .0
                .set(TEXT_FIELDS[usize::from(edit.field)], edit.value as u8),
            policy::OPTIONS => self.0.set(
                TEXT_FIELDS[usize::from(edit.field)],
                policy::choice(edit.field, selected),
            ),
            _ => return,
        }
        crate::settings::save::save();
    }
}

#[derive(Default)]
struct Model {
    state: State,
    hits: Hits,
    ready: bool,
    gate: SceneGate,
}

struct Frame {
    commands: Commands,
    rendering: State,
    next: MaybeUninit<State>,
    layout: Layout,
    values: Values,
    numbers: [[u8; 16]; 7],
    labels: [abi::Text; 7],
    caption: [u8; 128],
    #[cfg(feature = "vector-fonts")]
    publisher: u8,
}

use crust_platform::display_storage::{Published, TextStorage};
pub(crate) struct Owner {
    model: ModelCell<Model>,
    frame: UnsafeCell<Frame>,
    // The receipt replaces the scratch hits only after publication.
    scratch: UnsafeCell<Published<Hits>>,
    families: UnsafeCell<Vec<Text>>,
    sizes: UnsafeCell<Vec<Size>>,
    edit: Cell<Edit>,
    popup: Cell<*mut c_void>,
    // TextSettingsStorage.cpp checks the size and alignment of the native popup and preview.
    native: UnsafeCell<MaybeUninit<TextStorage>>,
}

struct Size {
    points: u8,
    label: [u8; 7],
}

impl Owner {
    #[inline(never)]
    pub(in crate::app) fn new(runtime: &'static abi::Runtime) -> Option<StableOwner<Self>> {
        unsafe { allocate(|p| Self::initialize(p, runtime)).map(StableOwner::from) }
    }

    // All fields are initialized before the stable target is exposed. Native
    // placement waits for enter so discarding a pending push needs no teardown.
    #[inline(never)]
    unsafe fn initialize(p: *mut Self, runtime: &'static abi::Runtime) {
        ModelCell::initialize(&raw mut (*p).model, runtime, |m| m.write(Model::default()));
        let f = (&raw mut (*p).frame).cast::<Frame>();
        (&raw mut (*f).commands).write(Commands::new(32));
        (&raw mut (*f).rendering).write(State::default());
        (&raw mut (*f).next).write(MaybeUninit::uninit());
        (&raw mut (*f).layout).write(Layout::default());
        (&raw mut (*f).values).write(Values::default());
        (&raw mut (*f).numbers).write([[0; 16]; 7]);
        (&raw mut (*f).labels).write([abi::Text::from_terminated(b"\0"); 7]);
        (&raw mut (*f).caption).write([0; 128]);
        #[cfg(feature = "vector-fonts")]
        (&raw mut (*f).publisher).write(0);
        (&raw mut (*p).families).write(UnsafeCell::new(Vec::new()));
        (&raw mut (*p).sizes).write(UnsafeCell::new(Vec::new()));
        (&raw mut (*p).edit).write(Cell::new(Edit::default()));
        (&raw mut (*p).popup).write(Cell::new(ptr::null_mut()));
    }

    unsafe fn storage(&self, op: Operation, data: *mut c_void) {
        (app().epub.text_storage)(op as u8, self.native.get().cast(), data)
    }
    fn fields(&self) -> Fields {
        Fields(crate::settings::table::live())
    }

    #[inline(never)]
    pub(in crate::app) unsafe fn enter(&self, tab: u8) -> bool {
        self.storage(Operation::Construct, self.popup.as_ptr().cast());
        let ready =
            self.load(tab).is_some() && (*self.frame.get()).commands.recover(app().resources);
        if !ready {
            // A pending render can still see this visit before the failed entry pops.
            self.popup.set(ptr::null_mut());
        }
        ready
    }

    unsafe fn load(&self, tab: u8) -> Option<()> {
        let services = app().resources;
        let fields = self.fields();
        let names = &mut *self.families.get();
        let mut family = 0;
        {
            let catalog = crate::font_sd::catalog::catalog(services.font_owner.get().cast());
            names.try_reserve_exact(1 + catalog.families().len()).ok()?;
            names.push(Text::copy(services.translate(ids::STR_NOTO_SANS).bytes()?).ok()?);
            for entry in catalog.families() {
                let name = entry.name().to_bytes();
                if fields.0.matches(at::sdFontFamilyName, name) {
                    family = names.len() as i32;
                }
                names.push(Text::copy(name).ok()?);
            }
        }
        self.reserve_sizes(fields.family(&mut [0; 32]))?;
        let (size, count) = self.rebuild_sizes(&fields);
        let mut state = State::new(
            tab,
            family,
            size,
            names.len() as u16,
            count,
            (services.language)(),
        );
        state.publisher_enabled = u8::from(cfg!(feature = "vector-fonts"));
        self.model.with(|m| m.state = state);
        Some(())
    }

    unsafe fn points(name: &[u8]) -> [u32; 8] {
        crate::font_sd::catalog::selectable(app().resources.font_owner.get().cast(), name).0
    }

    // Reserve before touching the live settings. A missing or unreadable SD
    // family can fall back to the four built-in sizes during ensureLoaded.
    unsafe fn reserve_sizes(&self, name: &[u8]) -> Option<()> {
        let count: usize = Self::points(name)
            .iter()
            .map(|w| w.count_ones() as usize)
            .sum();
        let sizes = &mut *self.sizes.get();
        sizes
            .try_reserve_exact(count.max(4).saturating_sub(sizes.len()))
            .ok()
    }

    unsafe fn rebuild_sizes(&self, fields: &Fields) -> (i32, u16) {
        let points = Self::points(fields.family(&mut [0; 32]));
        let sizes = &mut *self.sizes.get();
        sizes.clear();
        let mut best = 0;
        for point in 0..=u8::MAX {
            if points[usize::from(point / 32)] & (1 << (point % 32)) == 0 {
                continue;
            }
            if sizes.is_empty()
                || point.abs_diff(fields.0.get(at::fontPointSize))
                    < sizes[best].points.abs_diff(fields.0.get(at::fontPointSize))
            {
                best = sizes.len();
            }
            let mut label = [0; 7];
            super::super::settings::size_label(point, &mut label);
            sizes.push(Size {
                points: point,
                label,
            });
        }
        (best as i32, sizes.len() as u16)
    }

    pub(in crate::app) unsafe fn exit(&self) {
        self.forget();
        self.model.with(|m| m.ready = false);
        (*self.frame.get()).commands.clear();
        self.storage(Operation::Release, ptr::null_mut());
    }

    #[inline(never)]
    pub(in crate::app) unsafe fn input(&self, mut input: Input) -> bool {
        let popup = app()
            .epub
            .popup_input(NonNull::new_unchecked(self.popup.get()));
        if popup.changed != 0 {
            app::request_update();
        }
        if popup.consumed != 0 {
            return false;
        }
        let mut retry = false;
        let mut cancel = false;
        let effect = self.model.with(|m| {
            if m.gate.needs_input() {
                let admission = m.gate.input(&input);
                retry = admission.retry;
                cancel = m.gate.failed() && input.released & BACK != 0;
                if admission.consume || m.gate.failed() {
                    return None;
                }
            }
            if !m.state.interest(input.now_ms).due(&input) {
                return None;
            }
            if m.ready && m.hits.generation == u32::from(m.state.tab) + 1 && input.touch_flags != 0
            {
                if let Some(hit) = m.hits.hit(input.touch_x, input.touch_y) {
                    input.action = hit.action;
                    input.value = hit.value;
                }
            }
            Some(m.state.update(input))
        });
        if retry {
            app::request_update();
        }
        let Some(effect) = effect else { return cancel };
        if self.model.with(|m| m.gate.failed()) {
            app::request_update();
            return false;
        }
        if effect.invalidate != 0 {
            app::request_update();
        }
        let activate = effect.kind == EffectKind::Activate as u8;
        if input.action != 0
            && input.touch_flags & TOUCH_RELEASED != 0
            && (activate || effect.invalidate != 0 || input.action == 2)
        {
            (app().runtime.touch_feedback)(0);
        }
        if activate {
            self.activate(effect.value);
        }
        effect.kind == EffectKind::Cancel as u8
    }

    #[inline(never)]
    unsafe fn activate(&self, row: i32) {
        let fields = self.fields();
        let values = fields.sample();
        let edit = self.model.with(|m| m.state.edit(row, values));
        match edit.kind {
            policy::FAMILY | policy::SIZE => {
                let _lock = app().render_lock();
                if self.model.with(|m| m.gate.failed()) {
                    app::request_update();
                    return;
                }
                if !self.apply_font(&fields, edit) {
                    return;
                }
            }
            policy::SAVE => {}
            policy::OPTIONS | policy::PUBLISHER => {
                self.options(edit, &fields);
                app::request_update();
                return;
            }
            _ => return,
        }
        fields.commit(edit, 0);
        app::request_update();
    }

    unsafe fn apply_font(&self, fields: &Fields, edit: Edit) -> bool {
        let index = edit.value as usize;
        let owner = app().resources.font_owner.get().cast();
        if edit.kind == policy::SIZE {
            fields
                .0
                .set(at::fontPointSize, (&*self.sizes.get())[index].points);
        } else if index == 0 {
            if self.reserve_sizes(&[]).is_none() {
                return false;
            }
            fields.0.set(at::fontFamily, 0);
            fields.0.replace_name(at::sdFontFamilyName, &[]);
        } else {
            let name = (&*self.families.get())[index].bytes();
            if !crate::font_sd::catalog::catalog(owner)
                .families()
                .iter()
                .any(|e| e.name().to_bytes() == name)
            {
                return false;
            }
            let n = name.len().min(31);
            if self.reserve_sizes(&name[..n]).is_none() {
                return false;
            }
            fields.0.put_text(at::sdFontFamilyName, &name[..n]);
        }
        // RenderLock excludes a build. The view has already published next
        // into the model, and replay uses rendering and caption only. Reuse
        // the unoccupied output slot until the next view initializes it.
        use crust_app::settings::store::font::{Edit as FontEdit, Names};
        const _: () = assert!(
            size_of::<Names>() <= size_of::<State>() && align_of::<Names>() <= align_of::<State>()
        );
        let names = (*self.frame.get()).next.as_mut_ptr().cast::<Names>();
        names.write(Names::EMPTY);
        let mut selection = FontEdit::new(&fields.0, &mut *names);
        let data = ptr::from_mut(&mut selection).cast();
        #[cfg(feature = "vector-fonts")]
        self.storage(Operation::VectorFont, data);
        #[cfg(not(feature = "vector-fonts"))]
        {
            use crate::font_sd::catalog::{xp_sd_fonts_apply, Action};
            let mut request = MaybeUninit::uninit();
            let mut token = MaybeUninit::zeroed();
            let borrow = app().epub.fonts_ensure_loaded;
            borrow(
                Action::BorrowSettings as u32,
                request.as_mut_ptr(),
                token.as_mut_ptr(),
            );
            if !xp_sd_fonts_apply(owner, request.as_mut_ptr(), data) {
                borrow(
                    Action::Rejected as u32,
                    request.as_mut_ptr(),
                    token.as_mut_ptr(),
                );
            }
        }
        if edit.kind == policy::SIZE {
            self.model.with(|m| m.state.size = edit.value);
        } else {
            let (size, count) = self.rebuild_sizes(fields);
            self.model.with(|m| {
                m.state.family = edit.value;
                m.state.size = size;
                m.state.size_count = count;
                m.state.tabs[1].selected = size + 1;
            });
        }
        true
    }

    unsafe fn options(&self, mut edit: Edit, fields: &Fields) {
        let title = if edit.kind == policy::PUBLISHER {
            edit.count = 3;
            edit.selected = fields.0.get(at::publisherFonts);
            app().resources.translate(ids::STR_PUBLISHER_FONTS)
        } else {
            view::label(
                (app().resources.language)(),
                1,
                edit.field,
                0,
                ptr::null_mut(),
            )
        };
        self.edit.set(edit);
        let context = ptr::from_ref(self).cast_mut().cast();
        (app().epub.popup_show)(
            self.popup.get(),
            title,
            abi::Text::from_terminated(b"\0"),
            edit.count.into(),
            edit.selected.into(),
            option,
            context,
            choose,
            context,
        );
    }
}

unsafe fn publisher(index: u8) -> abi::Text {
    let keys = [
        ids::STR_STATE_OFF,
        ids::STR_PUBLISHER_FONTS_ACCENTS,
        ids::STR_PUBLISHER_FONTS_ALL,
    ];
    app()
        .resources
        .translate(*keys.get(usize::from(index)).unwrap_or(&keys[0]))
}
unsafe extern "C" fn option(
    raw: *mut c_void,
    index: u32,
    sink: abi::TextSink,
    ctx: *mut c_void,
) -> u8 {
    let edit = (*raw.cast::<Owner>()).edit.get();
    let mut scratch = [0u8; 16];
    let label = if edit.kind == policy::PUBLISHER {
        publisher(index as u8)
    } else {
        view::label(
            (app().resources.language)(),
            4,
            edit.field,
            index as u8,
            scratch.as_mut_ptr(),
        )
    };
    sink(ctx, label)
}
// Only this visit's live popup retains the choice target, until release.
unsafe extern "C" fn choose(raw: *mut c_void, index: i32) {
    let owner = &*raw.cast::<Owner>();
    let edit = owner.edit.get();
    owner.fields().commit(edit, index as u8);
}
