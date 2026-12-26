//! Utility scene shared by OPDS and plugins. The parent keeps the acquisition
//! target. The page owns its labels, preview and both interaction banks.
extern crate alloc;
use super::{abi, App, Child, Owner, View};
use crate::app::{dialog::Fonts, epub::details::layout, resources::Buffer, ModelCell};
use alloc::vec::Vec;
use core::{
    cell::{Cell, UnsafeCell},
    ffi::c_void,
    mem::{size_of, MaybeUninit},
    ptr,
};
use xp_core::i18n::ids::STR_DETAILS;
use xp_ui::{
    app::Services,
    ffi,
    model::{self, Effect, EffectKind, Input},
    runtime::SceneGate,
    scene::{Command, Error, Interaction, Rect},
    utility::{self as ui, Feedback, State},
};

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
mod replay;

const COMMANDS: u16 = 23;
const HITS: u16 = 2;

pub(in crate::app) struct Spec<'a> {
    pub header: &'a [u8],
    pub title: &'a [u8],
    pub author: &'a [u8],
    pub source: &'a [u8],
    pub metadata: &'a [u8],
    pub cover: &'a [u8],
    pub status: &'a [u8],
    pub copies: &'a [u8],
    pub holds: &'a [u8],
    pub heading: &'a [u8],
    pub description: &'a [u8],
    pub action: &'a [u8],
    pub show_cover: bool,
    pub html: bool,
    pub temporary: bool,
}

extern "C" {
    fn xp_native_details_surface(cover: abi::Text, temporary: bool) -> *mut c_void;
    fn xp_native_details_drop(surface: *mut c_void, taken: bool);
    fn xp_native_details_pages(surface: *mut c_void) -> *mut c_void;
    fn xp_native_details_first(surface: *mut c_void);
    #[cfg(not(feature = "band-only"))]
    fn xp_native_details_buffered(
        surface: *mut c_void,
        scene: *const ffi::SceneView,
        labels: *const *const u8,
    ) -> bool;
}

struct Surface(*mut c_void);
impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: The render lock withdraws the receipt before this unique surface drops.
        unsafe {
            let taken = {
                #[cfg(all(
                    feature = "display-uc8253",
                    target_os = "none",
                    not(feature = "app-test")
                ))]
                {
                    replay::detach(self.0)
                }
                #[cfg(not(all(
                    feature = "display-uc8253",
                    target_os = "none",
                    not(feature = "app-test")
                )))]
                {
                    false
                }
            };
            xp_native_details_drop(self.0, taken)
        }
    }
}

#[derive(Default)]
struct Model {
    state: State,
    feedback: Feedback,
    gate: SceneGate,
    hits: *const Interaction,
    count: usize,
    pending: Option<Rect>,
}

struct Labels {
    app: &'static App,
    data: Vec<u8>,
    offsets: [usize; 12],
    html: bool,
    size: (i16, i16),
    description_len: usize,
}
impl Labels {
    fn text(&self, h: u32) -> abi::Text {
        if h == ui::MORE_LABEL {
            return unsafe { self.app.resources.translate(STR_DETAILS) };
        }
        let i = match h {
            ui::TITLE => 0,
            ui::BODY => 1,
            ui::AUTHOR..=ui::ACTION_LABEL => (h - ui::AUTHOR + 2) as usize,
            _ => return abi::Text::from_terminated(b"\0"),
        };
        let end = if h == ui::DESCRIPTION {
            self.offsets[i] + self.description_len + 1
        } else {
            self.offsets[i + 1]
        };
        abi::Text::from_terminated(&self.data[self.offsets[i]..end])
    }

    // Run on the loop task with the render lock. The plain fallback shrinks
    // the description in place and keeps the other label addresses stable.
    unsafe fn layout(&mut self, surface: *mut c_void, rect: Rect) {
        self.size = (rect.w, rect.h);
        let start = self.offsets[9];
        let mut length = self.offsets[10] - start - 1;
        self.html = layout(
            self.data.as_mut_ptr().add(start),
            &mut length,
            rect.w as u16,
            rect.h as u16,
            xp_native_details_pages(surface),
        );
        if self.html {
            xp_native_details_first(surface);
        } else {
            self.description_len = length;
            self.data[start + length] = 0;
        }
    }
}
impl ui::Texts for Labels {
    fn present(&self, h: u32) -> Result<bool, Error> {
        Ok(unsafe { *self.text(h).data != 0 })
    }
    fn height(&self, h: u32, font: i32, width: i16, style: u8, lines: u8) -> Result<i16, Error> {
        Ok(unsafe {
            self.app
                .resources
                .wrapped_height(self.text(h), font, width, style, lines)
        })
    }
}

struct Page {
    app: &'static App,
    model: ModelCell<Model>,
    surface: Surface,
    // Only loop-side layout mutates labels and it holds the render lock.
    // The display receipt borrows the packed text until the next forget.
    labels: UnsafeCell<Labels>,
    arena: Buffer,
    show_cover: bool,
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "app-test")
    ))]
    record: UnsafeCell<MaybeUninit<replay::Record>>,
}

#[inline(never)]
pub(in crate::app) fn create(app: &'static App, s: Spec<'_>) -> Option<Owner> {
    let fields = [
        s.title,
        s.header,
        s.author,
        s.source,
        s.metadata,
        s.status,
        s.copies,
        s.holds,
        s.heading,
        s.description,
        s.action,
    ];
    let size = fields
        .iter()
        .try_fold(fields.len(), |n, v| n.checked_add(v.len()))?;
    let mut data = Vec::new();
    data.try_reserve_exact(size).ok()?;
    let mut offsets = [0; 12];
    for (i, v) in fields.iter().enumerate() {
        data.extend_from_slice(v);
        data.push(0);
        offsets[i + 1] = data.len();
    }
    let bytes = usize::from(COMMANDS) * size_of::<Command>()
        + 2 * usize::from(HITS) * size_of::<Interaction>();
    let arena = Buffer::allocate(app.resources, 0, bytes)?;
    let mut model = Model::default();
    model.state.kind = ui::Screen::Details as u8;
    model.state.init();
    unsafe {
        let raw = xp_native_details_surface(abi::Text::from_bytes(s.cover), s.temporary);
        if raw.is_null() {
            return None;
        }
        let surface = Surface(raw);
        Owner::session(|out: *mut Child<Page>| {
            let p = &raw mut (*out).view;
            (&raw mut (*p).app).write(app);
            (&raw mut (*p).model).write(ModelCell::new(model, app.runtime));
            (&raw mut (*p).surface).write(surface);
            (&raw mut (*p).arena).write(arena);
            (&raw mut (*p).show_cover).write(s.show_cover);
            (&raw mut (*p).labels).write(UnsafeCell::new(Labels {
                app,
                data,
                offsets,
                html: s.html,
                size: (0, 0),
                description_len: s.description.len(),
            }));
            (&raw mut (*out).accepted).write(Cell::new(Some(false)));
        })
    }
}

impl View for Page {
    fn enter(&self) {
        unsafe {
            (self.app.epub.log)(
                0,
                abi::Text::from_bytes(b"ACT"),
                abi::Text::from_bytes(b"Entering activity: Details"),
            )
        };
        self.app.request(false)
    }
    fn exit(&self) {
        unsafe {
            self.forget();
            (self.app.epub.log)(
                0,
                abi::Text::from_bytes(b"ACT"),
                abi::Text::from_bytes(b"Exiting activity: Details"),
            );
        }
    }
    #[inline(never)]
    fn update(&self, input: Input) -> Effect {
        if let Some(rect) = self.model.with(|m| m.pending) {
            let _guard = self.app.render_lock();
            unsafe { (&mut *self.labels.get()).layout(self.surface.0, rect) };
            self.model.with(|m| m.pending = None);
            return Effect {
                invalidate: 1,
                ..Default::default()
            };
        }
        let effect = self.model.with(|m| {
            let admission = m.gate.input(&input);
            if admission.consume || m.gate.failed() {
                return Effect {
                    kind: if m.gate.failed() && input.released & model::BACK != 0 {
                        EffectKind::Cancel as u8
                    } else {
                        0
                    },
                    invalidate: admission.retry.into(),
                    ..Default::default()
                };
            }
            if !m.state.interest(input.now_ms).due(&input) {
                return Effect::default();
            }
            let hits = (!m.hits.is_null())
                .then(|| unsafe { core::slice::from_raw_parts(m.hits, m.count) });
            m.state.update(&input, hits, &m.feedback).navigation
        });
        if effect.reserved[0] != 0 {
            unsafe { (self.app.runtime.touch_feedback)(0) };
        }
        effect
    }
    fn description(&self) -> bool {
        // XpDefinitionNativeTransfer::Bytes borrows the title and description
        // through the synchronous payload copy. Render only reads these spans.
        #[repr(C)]
        struct Transfer {
            labels: *const abi::Text,
            unused: *const c_void,
            kind: u8,
            html: bool,
        }
        unsafe {
            let labels = &*self.labels.get();
            let body = labels.text(ui::DESCRIPTION);
            if *body.data == 0 {
                return true;
            }
            let spans = [labels.text(ui::TITLE), body];
            let mut transfer = Transfer {
                labels: spans.as_ptr(),
                unused: ptr::null(),
                kind: 2,
                html: labels.html,
            };
            crate::app::definition::xp_app_definition_open_native((&raw mut transfer).cast()) != 0
        }
    }
    #[inline(never)]
    fn render(&self, _: &mut abi::RenderToken) -> bool {
        if !unsafe { self.paint() } {
            self.model.with(|m| {
                if cfg!(feature = "band-only") {
                    m.gate.reject_until_input()
                } else {
                    m.gate.reject()
                }
                m.hits = ptr::null();
                m.state.active_action = 0;
                m.state.contact_held = 0;
                m.state.dragging = 0;
                m.state.flash_pending = 0;
                m.state.last_drag_x = -1;
                m.state.last_repeat = 0;
            })
        }
        true
    }
}

impl Page {
    /// Before the labels or the commands change.
    unsafe fn forget(&self) {
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "app-test")
        ))]
        replay::forget(self.record.get().cast());
    }
    unsafe fn paint(&self) -> bool {
        let surface = self.surface.0;
        self.forget();
        let labels = &*self.labels.get();
        let commands = self.arena.as_ptr().cast::<Command>();
        let first = commands.add(COMMANDS as usize).cast::<Interaction>();
        let (state, mut feedback, hits) = self.model.with(|m| {
            (
                m.state,
                m.feedback,
                if m.hits == first {
                    first.add(HITS as usize)
                } else {
                    first
                },
            )
        });
        let buffer = ffi::Buffer {
            commands,
            hits,
            command_capacity: COMMANDS,
            hit_capacity: HITS,
        };
        let mut facts = MaybeUninit::<ui::Facts>::uninit();
        (self.app.resources.theme_snapshot)(ptr::null_mut(), facts.as_mut_ptr());
        let facts = facts.assume_init_mut();
        facts.metrics.show_cover = self.show_cover.into();
        facts.metrics.html_description = labels.html.into();
        let mut scene = core::mem::zeroed::<ffi::SceneView>();
        if ui::build_scene(
            &state,
            facts,
            &mut Fonts(self.app.resources),
            labels,
            &buffer,
            &mut feedback,
            &mut scene,
            ui::view,
        ) == 0
        {
            return false;
        }
        let r = feedback.description;
        if labels.html && r.w > 0 && r.h > 0 && labels.size != (r.w, r.h) {
            self.model.with(|m| m.pending = Some(r));
            return true;
        }
        let strings: [*const u8; 12] = core::array::from_fn(|i| {
            labels
                .text(match i {
                    0 => ui::TITLE,
                    1 => ui::BODY,
                    _ => ui::AUTHOR + i as u32 - 2,
                })
                .data
        });
        let publish = || {
            self.model.with(|m| {
                m.gate.publish(true);
                m.state.publish(&state);
                m.feedback = feedback;
                m.hits = scene.interactions;
                m.count = scene.interaction_count as usize;
            });
            (self.app.resources.refresh)(scene.refresh);
        };
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "app-test")
        ))]
        {
            let operands = replay::Operands::new(surface, strings);
            let commands = core::slice::from_raw_parts_mut(commands, scene.command_count.into());
            if operands.has_page() {
                let font = crate::app::epub::details::preview_font(self.app);
                for command in commands.iter_mut().filter(|c| c.resource == replay::HTML) {
                    command.font = font;
                }
            }
            if let Some(shown) = replay::show(self.app, &operands, commands) {
                publish();
                shown.finish(
                    self.record.get().cast(),
                    surface,
                    operands,
                    commands.as_ptr(),
                );
                return true;
            }
        }
        #[cfg(not(feature = "band-only"))]
        if xp_native_details_buffered(surface, &scene, strings.as_ptr()) {
            publish();
            return true;
        }
        false
    }
}

#[cfg(feature = "ui-oracle")]
#[no_mangle]
pub extern "C" fn xp_details_oracle_launch(html: bool, cover: bool) -> bool {
    let Some(app) = crate::app::app() else {
        return false;
    };
    let spec = Spec {
        header: b"Fixture catalog",
        title: b"The Observatory",
        author: b"Synthetic Author",
        source: b"Local fixture",
        metadata: b"Edition 1 | English",
        status: b"Available",
        copies: b"2 copies",
        holds: b"No holds",
        heading: b"Description",
        html,
        description: if html {
            b"<h2>A clear night</h2><p>A <b>synthetic</b> description with <i>styled text</i>.</p><p>Explore the observatory and its library.</p>"
        } else {
            b"A synthetic description of an observatory and its library. Every title and author in this fixture is public test data."
        },
        show_cover: html || cover,
        cover: if cover { b"/OracleCover.png" } else { b"" },
        action: b"Read fixture",
        temporary: false,
    };
    let Some(owner) = create(app, spec) else {
        return false;
    };
    app.input.borrow_mut().reset();
    app.navigation.replace(owner, app);
    true
}
