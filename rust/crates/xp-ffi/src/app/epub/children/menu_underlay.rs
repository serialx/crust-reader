use super::{
    bookmark_window, chapters, clipping_window,
    launch::menu_progress,
    list::{BandResources, Drawing, HeaderSample, Presentation},
    list_navigation::{install, Navigation},
    menu::Items,
    menu_view::{MenuRows, Toggles},
    owned::{allocate, ListFrame, Menu, Percent},
    percent::Labels,
    physical::Physical,
};
use crate::app::{
    abi,
    epub::EpubSession,
    resources::Text,
    scene::{
        self,
        list::{Replay, Use},
    },
    startup::replay::Receipt,
};
use core::{
    ffi::c_void,
    mem::{offset_of, size_of},
    ptr::{self, NonNull},
};
use xp_core::glyph::GlyphTarget;
use xp_ui::{
    ffi::{Paint, SceneView},
    reader_chrome::{
        list::{self, Screen},
        menu,
        runtime::ThemeMode,
        ListModel,
    },
    scene::{Command, Rect, Refresh, Scene},
};

extern crate alloc;

#[derive(Clone, Copy)]
struct Completed {
    command_count: u16,
    items: Items,
    selected: i32,
    top: i32,
    active: i32,
    menu: menu::State,
    toggles: Toggles,
    header: HeaderSample,
}

#[derive(Clone, Copy)]
pub(in crate::app::epub) struct Visit {
    page: i32,
    pages: i32,
    progress: Option<i32>,
    completed: Option<Completed>,
}

impl Visit {
    pub(super) fn new(
        page: i32,
        pages: i32,
        progress: Option<i32>,
    ) -> Option<alloc::boxed::Box<Self>> {
        unsafe {
            allocate(|out: *mut Self| {
                out.write(Self {
                    page,
                    pages,
                    progress,
                    completed: None,
                })
            })
        }
    }
}

use super::super::state::ChildIntent;

pub(super) fn completed(
    parent: &EpubSession,
    owner: &Menu,
    paint: &Presentation<'_>,
    menu: menu::State,
    toggles: Toggles,
) {
    let list = &paint.frame.next.list;
    let frame = paint.header.map(|header| Completed {
        command_count: paint.list.command_count,
        items: owner.items,
        selected: list.selected,
        top: list.top,
        active: list.active,
        menu,
        toggles,
        header,
    });
    parent.model(|s| {
        if let ChildIntent::Menu(Some(visit)) = &mut s.child {
            visit.completed = frame
        }
    });
}

pub(super) fn obscured(parent: &EpubSession) {
    parent.model(|s| {
        if let ChildIntent::Menu(Some(visit)) = &mut s.child {
            visit.completed = None
        }
    });
}

impl Completed {
    fn rows<'a>(
        &'a self,
        services: &'static abi::Resources,
        title: &'a Text,
        progress: &'a Text,
    ) -> MenuRows<'a> {
        MenuRows {
            owner: None,
            services,
            items: &self.items,
            title,
            progress,
            state: self.menu,
            toggles: self.toggles,
        }
    }

    #[inline(never)]
    fn build(
        &self,
        services: &'static abi::Resources,
        rows: &mut MenuRows<'_>,
        physical: &Physical,
        extra: u16,
    ) -> Option<(alloc::boxed::Box<ListFrame>, u16)> {
        let mut frame = unsafe { allocate(|out| ListFrame::initialize(out, 0)) }?;
        frame.commands = super::commands::Commands::fixed(self.command_count.checked_add(extra)?);
        unsafe { physical.sample_theme(services, &mut frame.theme, ThemeMode::List) }.ok()?;
        let mut snapshot = ListModel::new(self.selected);
        snapshot.list.top = self.top;
        snapshot.list.active = self.active;
        snapshot.list.follow = 0;
        let base = unsafe {
            frame.build_scene(
                snapshot,
                list::Screen::Menu,
                services,
                rows,
                self.items.actions().len() as u16,
                19,
            )
        }
        .ok()?;
        Some((frame, base.command_count))
    }
}

pub(super) struct MenuNavigation {
    completed: Completed,
    title: Text,
    progress: Text,
    services: &'static abi::Resources,
    physical: &'static Physical,
}

pub(super) struct ChapterNavigation {
    pub(super) parent: *const EpubSession,
    pub(super) selected: i32,
    pub(super) top: i32,
    pub(super) active: i32,
}

pub(super) fn handoff(parent: &EpubSession, owner: &Menu) {
    let Some(completed) = parent.model(|state| match &state.child {
        ChildIntent::Menu(Some(visit)) => visit.completed,
        _ => None,
    }) else {
        return;
    };
    let (Ok(title), Ok(progress)) = (
        Text::copy(owner.title.bytes()),
        Text::copy(owner.progress.bytes()),
    ) else {
        return;
    };
    let nav = Navigation::Menu(MenuNavigation {
        completed,
        title,
        progress,
        services: parent.resources,
        physical: &parent.leaves.child_drawing,
    });
    let slot = unsafe { &raw const (*owner.frame.get()).list.theme };
    install(slot.cast(), nav);
}

pub(super) fn handoff_chapters(parent: &EpubSession, owner: &super::owned::Chapters) {
    if !parent.preserve_page_on_shortage() || !owner.model.with(|model| model.ready) {
        return;
    }
    let frame = unsafe { &(*owner.frame.get()).list };
    let list = &frame.next.list;
    install(
        core::ptr::from_ref(&frame.theme).cast(),
        Navigation::Chapters(ChapterNavigation {
            parent,
            selected: list.selected,
            top: list.top,
            active: list.active,
        }),
    );
}

pub(super) fn menu_rows(nav: &MenuNavigation, delivery: *mut c_void) -> bool {
    let mut rows = nav.completed.rows(nav.services, &nav.title, &nav.progress);
    let Some((frame, count)) = nav
        .completed
        .build(nav.services, &mut rows, nav.physical, 0)
    else {
        return false;
    };
    if count != nav.completed.command_count {
        return false;
    }
    deliver_navigation(
        &frame,
        count,
        &mut rows,
        nav.services,
        list::Screen::Menu,
        &nav.completed.header,
        delivery,
    )
}

pub(super) fn deliver_navigation(
    frame: &ListFrame,
    count: u16,
    rows: &mut dyn super::list::Rows,
    services: &'static abi::Resources,
    kind: list::Screen,
    header: *const HeaderSample,
    delivery: *mut c_void,
) -> bool {
    let scene = Scene {
        commands: &frame.commands.as_slice()[..usize::from(count)],
        text: &[],
        interactions: &[],
        generation: 1,
        refresh: Refresh::None,
    };
    let view = SceneView {
        commands: scene.commands.as_ptr(),
        text: ptr::null(),
        interactions: ptr::null(),
        generation: 1,
        command_count: count,
        text_len: 0,
        interaction_count: 0,
        refresh: Refresh::None as u8,
        reserved: 0,
    };
    let mut drawing = Drawing { rows, services };
    let paint = Paint {
        context: ptr::from_mut(&mut drawing).cast(),
        clear: None,
        text: None,
        resource_valid: Some(Drawing::valid),
        resource: Some(Drawing::paint),
    };
    let args = BandResources {
        text: Drawing::label,
        frozen: header,
        observed: ptr::null_mut(),
        kind,
        flags: 0,
        storage: ptr::null_mut(),
        labels: super::list::ReplayLabels::NONE,
        replay: None,
        delivery,
        overlay_count: 0,
        cuts: ptr::null_mut(),
    };
    let delivered = unsafe {
        scene::try_bands(
            &scene,
            scene::SimpleScreen::ReaderList,
            ptr::from_ref(&args).cast(),
            core::mem::size_of_val(&args),
            &view,
            &paint,
        )
    }
    .is_some();
    delivered
}

const INTERVAL: u32 = 0x4000_0000;

struct Layers<'a, 'b> {
    base: Drawing<'a>,
    labels: &'b Labels<'b>,
}
impl Layers<'_, '_> {
    unsafe extern "C" fn label(ctx: *mut c_void, handle: u32) -> *const u8 {
        let layers = unsafe { &*ctx.cast::<Self>() };
        let value = if handle & INTERVAL != 0 {
            layers.labels.text(handle ^ INTERVAL)
        } else {
            layers.base.rows.text(handle)
        };
        value.map_or(ptr::null(), |v| v.data)
    }
    unsafe extern "C" fn valid(ctx: *mut c_void, handle: u32, generation: u32) -> u8 {
        let layers = unsafe { &*ctx.cast::<Self>() };
        if handle & INTERVAL != 0 {
            unsafe {
                Labels::valid(
                    ptr::from_ref(layers.labels).cast_mut().cast(),
                    handle ^ INTERVAL,
                    generation,
                )
            }
        } else {
            unsafe {
                Drawing::valid(
                    ptr::from_ref(&layers.base).cast_mut().cast(),
                    handle,
                    generation,
                )
            }
        }
    }
    unsafe extern "C" fn draw(
        ctx: *mut c_void,
        target: *const GlyphTarget,
        c: *const Command,
        clip: Rect,
    ) {
        let layers = unsafe { &*ctx.cast::<Self>() };
        if unsafe { (*c).resource } & INTERVAL != 0 {
            let mut command = unsafe { *c };
            command.resource ^= INTERVAL;
            unsafe {
                Labels::paint(
                    ptr::from_ref(layers.labels).cast_mut().cast(),
                    target,
                    &command,
                    clip,
                )
            };
        } else {
            unsafe {
                Drawing::paint(
                    ptr::from_ref(&layers.base).cast_mut().cast(),
                    target,
                    c,
                    clip,
                )
            };
        }
    }
}

#[inline(never)]
pub(super) unsafe fn present(
    parent: &EpubSession,
    physical: &Physical,
    owner: &Percent,
    labels: &Labels<'_>,
    overlay: &SceneView,
    slot: *mut c_void,
    delivery: *mut Delivery,
    refresh: impl FnOnce(),
) -> bool {
    let Some(visit) = parent.model(|s| match &s.child {
        ChildIntent::Percent(Some(visit)) => Some(**visit),
        _ => None,
    }) else {
        return false;
    };
    let Some(saved) = &visit.completed else {
        return false;
    };
    let access = unsafe { parent.borrowed_resources() };
    let Some(book) = parent.book(&access) else {
        return false;
    };
    let Some(title) =
        super::super::book::with_book_text(book, super::super::session_book::title, |title| {
            Text::copy(unsafe { title.bytes() }?).ok()
        })
        .flatten()
    else {
        return false;
    };
    let Some(progress) = menu_progress(
        parent.resources,
        visit.page,
        visit.pages,
        visit.progress.unwrap_or(0),
        visit.progress.is_some(),
    ) else {
        return false;
    };
    let mut rows = saved.rows(parent.resources, &title, &progress);
    let Some((mut frame, base_count)) =
        saved.build(parent.resources, &mut rows, physical, overlay.command_count)
    else {
        return false;
    };
    let count = usize::from(base_count) + usize::from(overlay.command_count);
    let Some(commands) = frame.commands.as_mut_slice().get_mut(..count) else {
        return false;
    };
    let overlay_commands = unsafe {
        core::slice::from_raw_parts(overlay.commands, usize::from(overlay.command_count))
    };
    for (dest, source) in commands[usize::from(base_count)..]
        .iter_mut()
        .zip(overlay_commands)
    {
        *dest = *source;
        if dest.resource != 0 {
            dest.resource |= INTERVAL
        }
    }
    let scene = Scene {
        commands,
        text: &[],
        interactions: &[],
        generation: 1,
        refresh: Refresh::None,
    };
    let view = SceneView {
        commands: commands.as_ptr(),
        command_count: commands.len() as u16,
        ..*overlay
    };
    let mut layers = Layers {
        base: Drawing {
            rows: &mut rows,
            services: parent.resources,
        },
        labels,
    };
    let paint = Paint {
        context: ptr::from_mut(&mut layers).cast(),
        clear: None,
        text: None,
        resource_valid: Some(Layers::valid),
        resource: Some(Layers::draw),
    };
    let args = BandResources {
        text: Layers::label,
        frozen: &saved.header,
        observed: ptr::null_mut(),
        kind: list::Screen::Menu,
        flags: 0,
        storage: slot,
        labels: super::list::ReplayLabels::NONE,
        replay: REPLAY,
        delivery: delivery.cast(),
        overlay_count: overlay.command_count,
        cuts: ptr::null_mut(),
    };
    let Some(_source) = (unsafe {
        scene::try_bands(
            &scene,
            scene::SimpleScreen::ReaderList,
            ptr::from_ref(&args).cast(),
            core::mem::size_of_val(&args),
            &view,
            &paint,
        )
    }) else {
        return false;
    };
    if !slot.is_null() {
        unsafe {
            Record::complete(
                slot,
                list::Screen::Menu,
                false,
                overlay.command_count,
                Rows::Percent(owner, parent),
            )
        };
    }
    refresh();
    true
}

// The retained Percent child owns the stock interval commands and labels. Its menu sibling has already exited.
pub(super) unsafe fn replay_percent(
    owner: &Percent,
    parent: &EpubSession,
    count: u16,
    delivery: *mut Delivery,
) -> bool {
    let frame = unsafe { &*owner.frame.get() };
    if usize::from(count) > frame.commands.len() {
        return false;
    }
    let labels = Labels::new(parent.leaves, parent.resources, &frame.labels);
    let view = SceneView {
        commands: frame.commands.as_ptr(),
        command_count: count,
        text: ptr::null(),
        interactions: ptr::null(),
        generation: 1,
        text_len: 0,
        interaction_count: 0,
        refresh: Refresh::None as u8,
        reserved: 0,
    };
    unsafe {
        present(
            parent,
            &parent.leaves.child_drawing,
            owner,
            &labels,
            &view,
            ptr::null_mut(),
            delivery,
            || {},
        )
    }
}

// The displayed reader list. The record overlays the frame's spent theme, or the
// percent layout, until the child forgets its source. Native code reads only the
// receipt and the kind. Files and Library keep their own native record. A module
// of its own would change how the crate is split into code generation units, and
// that grows the frames of unrelated dialog, font and sleep functions.
type Raw = *mut c_void;

/// Label owners outlive the source. Each child forgets it before a repaint or drop.
#[derive(Clone, Copy)]
pub(super) enum RowLabels {
    Menu(*const Menu, *const abi::Resources),
    Chapters(*const chapters::Window, *const abi::Resources, bool),
    Bookmarks(*const bookmark_window::Window, *const EpubSession),
    Clippings(*const clipping_window::Window, *const abi::Resources),
    End(NonNull<c_void>, *const abi::Resources),
}

#[derive(Clone, Copy)]
pub(super) enum Rows {
    List(*const Command, RowLabels),
    /// The combined commands expire with each update. Rebuild both layers.
    Percent(*const Percent, *const EpubSession),
}

#[repr(C)]
pub(super) struct Record {
    receipt: Receipt,
    kind: Screen,
    empty: bool,
    /// Every list command, or only the overlay's for percent.
    count: u16,
    rows: Rows,
}

/// One synchronous visit or copy. Matches XpReaderListDelivery. Navigation and
/// percent lend their labels from the rebuilt screen instead.
#[repr(C)]
pub(super) struct Delivery {
    record: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    text: Option<unsafe extern "C" fn(Raw, u32) -> *const u8>,
    owner: Raw,
    header: Raw,
    kind: Screen,
    empty: bool,
    overlay: bool,
    repeat: bool,
}

const _: () = {
    assert!(offset_of!(Record, kind) == 52 && size_of::<Record>() <= size_of::<list::Theme>());
    assert!(size_of::<Record>() <= size_of::<xp_ui::utility::Layout>());
    assert!(size_of::<Delivery>() == 32 && offset_of!(Delivery, kind) == 28);
};

pub(super) const REPLAY: Option<Replay> = Some(xp_reader_list_replay);

impl Record {
    // Preparation has filled the receipt. The renderer publishes it only when the
    // caller releases the painted frame, so no visitor can see these words early.
    pub(super) unsafe fn complete(slot: Raw, kind: Screen, empty: bool, count: u16, rows: Rows) {
        let record = slot.cast::<Self>();
        ptr::addr_of_mut!((*record).kind).write(kind);
        ptr::addr_of_mut!((*record).empty).write(empty);
        ptr::addr_of_mut!((*record).count).write(count);
        ptr::addr_of_mut!((*record).rows).write(rows);
    }
}

unsafe extern "C" fn label(record: Raw, handle: u32) -> *const u8 {
    let Rows::List(_, labels) = (*record.cast::<Record>()).rows else {
        return ptr::null();
    };
    match labels {
        RowLabels::Menu(menu, services) => {
            super::menu_view::replay_label(&*menu, &*services, handle)
        }
        RowLabels::Chapters(window, services, present) => {
            super::chapter_view::replay_label(&*window, &*services, present, handle)
        }
        RowLabels::Bookmarks(window, parent) => {
            super::bookmark_view::replay_label(&*window, &*parent, handle)
        }
        RowLabels::Clippings(window, services) => {
            super::clipping_view::replay_label(&*window, &*services, handle)
        }
        RowLabels::End(owner, services) => super::end::replay_label(owner, &*services, handle),
    }
}

// The render lock pins the child, its commands and labels through the visit.
#[no_mangle]
unsafe extern "C" fn xp_reader_list_replay(
    slot: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if slot.is_null() || visit.is_some() != out.is_null() {
        return false;
    }
    let repeat = repeat && !out.is_null();
    match (*slot.cast::<Record>()).rows {
        Rows::List(..) => list_rows(slot, visit, context, out, repeat),
        Rows::Percent(..) => percent_rows(slot, visit, context, out, repeat),
    }
}

// Separate frames keep the menu rebuild off the plain list visit. In both, a
// refused repeatable copy falls back to one frozen plan.
#[inline(never)]
unsafe fn list_rows(slot: Raw, visit: Use, context: Raw, out: Raw, repeat: bool) -> bool {
    let record = slot.cast::<Record>();
    let Rows::List(commands, _) = (*record).rows else {
        return false;
    };
    let view = SceneView {
        commands,
        text: ptr::null(),
        interactions: ptr::null(),
        generation: 1,
        command_count: (*record).count,
        text_len: 0,
        interaction_count: 0,
        refresh: Refresh::None as u8,
        reserved: 0,
    };
    let mut request = delivery(slot, visit, context, out, repeat);
    loop {
        let done = !scene::xp_native_simple_band_prepare(
            scene::SimpleScreen::ReaderList,
            ptr::null(),
            size_of::<Delivery>(),
            &view,
            ptr::null(),
            ptr::from_mut(&mut request).cast(),
        )
        .is_null();
        if done || !core::mem::take(&mut request.repeat) {
            return done;
        }
    }
}

#[inline]
unsafe fn delivery(slot: Raw, visit: Use, context: Raw, out: Raw, repeat: bool) -> Delivery {
    let record = slot.cast::<Record>();
    Delivery {
        record: slot,
        visit,
        context,
        out,
        text: Some(label),
        owner: slot,
        header: ptr::null_mut(),
        kind: (*record).kind,
        empty: (*record).empty,
        overlay: false,
        repeat,
    }
}

#[inline(never)]
unsafe fn percent_rows(slot: Raw, visit: Use, context: Raw, out: Raw, repeat: bool) -> bool {
    let record = slot.cast::<Record>();
    let Rows::Percent(owner, parent) = (*record).rows else {
        return false;
    };
    let mut request = delivery(slot, visit, context, out, repeat);
    loop {
        let done = replay_percent(&*owner, &*parent, (*record).count, &mut request);
        if done || !core::mem::take(&mut request.repeat) {
            return done;
        }
    }
}

// Labels are collected here so that no painter keeps them on its frame.
#[inline(never)]
pub(super) unsafe fn retain(
    slot: Raw,
    kind: Screen,
    empty: bool,
    view: &SceneView,
    rows: &dyn super::list::Rows,
) {
    Record::complete(
        slot,
        kind,
        empty,
        view.command_count,
        Rows::List(view.commands, rows.replay_labels()),
    );
}
