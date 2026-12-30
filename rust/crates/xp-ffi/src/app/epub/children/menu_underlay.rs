#![allow(unsafe_code)]
use super::{
    bookmark_window, chapters, clipping_window,
    displayed::{self, Delivery, Labels as Leaves, Live, Rebuild, Rows, INTERVAL},
    launch::menu_progress,
    list::{Drawing, HeaderSample, Presentation},
    list_navigation::{install, Navigation},
    menu::Items,
    menu_view::{MenuRows, Toggles},
    owned::{allocate, ListFrame, Menu, Percent},
    percent::Labels,
    physical::Physical,
};
use crate::app::{abi, epub::EpubSession, resources::Text};
use core::{
    ffi::c_void,
    ptr::{self, NonNull},
};
use xp_ui::{
    ffi::SceneView,
    reader_chrome::{
        list::{self, Screen},
        menu,
        runtime::ThemeMode,
        ListModel,
    },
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
    #[cfg(target_pointer_width = "64")]
    let slot = owner
        .frame
        .get()
        .wrapping_byte_add(core::mem::offset_of!(super::owned::MenuFrame, list.shown));
    #[cfg(not(target_pointer_width = "64"))]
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
        #[cfg(target_pointer_width = "64")]
        core::ptr::from_ref(&frame.shown).cast(),
        #[cfg(not(target_pointer_width = "64"))]
        core::ptr::from_ref(&frame.theme).cast(),
        Navigation::Chapters(ChapterNavigation {
            parent,
            selected: list.selected,
            top: list.top,
            active: list.active,
        }),
    );
}

pub(super) fn menu_rows(nav: &MenuNavigation, delivery: &mut Rebuild<'_>) -> bool {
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
        delivery,
    )
}

pub(super) fn deliver_navigation(
    frame: &ListFrame,
    count: u16,
    rows: &mut dyn super::list::Rows,
    services: &'static abi::Resources,
    kind: list::Screen,
    delivery: &mut Rebuild<'_>,
) -> bool {
    let mut drawing = Drawing { rows, services };
    let labels = Leaves {
        kind: kind as u8,
        flag: false,
        overlay: false,
        text: Drawing::label,
        owner: ptr::from_mut(&mut drawing).cast(),
        header: ptr::null_mut(),
    };
    // The caller of the kept screen holds the render lock.
    unsafe { delivery.record(&frame.commands.as_slice()[..usize::from(count)], &labels) }
}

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
}

/// What to do with the menu and the percent dialog above it.
pub(super) enum Request<'a> {
    /// Show it and record it in this slot.
    Show(displayed::Slot),
    /// Lend the shown picture again.
    Lend(&'a mut Delivery),
}

#[inline(never)]
pub(super) unsafe fn present(
    parent: &EpubSession,
    physical: &Physical,
    owner: &Percent,
    labels: &Labels<'_>,
    overlay: &SceneView,
    request: Request<'_>,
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
    let mut layers = Layers {
        base: Drawing {
            rows: &mut rows,
            services: parent.resources,
        },
        labels,
    };
    let leaves = Leaves {
        kind: Screen::Menu as u8,
        flag: false,
        overlay: true,
        text: Layers::label,
        owner: ptr::from_mut(&mut layers).cast(),
        header: ptr::null_mut(),
    };
    let slot = match request {
        Request::Show(slot) => slot,
        Request::Lend(delivery) => return delivery.deliver(commands, &leaves),
    };
    let Some(shown) =
        displayed::prepare(slot, commands, &leaves, Some(saved.header), ptr::null_mut())
    else {
        return false;
    };
    shown.retain(
        Screen::Menu as u8,
        false,
        overlay.command_count,
        Rows::Percent(owner, parent),
    );
    refresh();
    true
}

// The retained Percent child owns the stock interval commands and labels. Its menu sibling has already exited.
pub(super) unsafe fn replay_percent(
    owner: &Percent,
    parent: &EpubSession,
    count: u16,
    delivery: &mut Delivery,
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
        refresh: xp_ui::scene::Refresh::None as u8,
        reserved: 0,
    };
    unsafe {
        present(
            parent,
            &parent.leaves.child_drawing,
            owner,
            &labels,
            &view,
            Request::Lend(delivery),
            || {},
        )
    }
}

/// The labels of a displayed list. Each child forgets its source before a repaint or drop.
#[derive(Clone, Copy)]
pub(in crate::app) enum RowLabels {
    Menu(*const Menu, *const abi::Resources),
    Chapters(*const chapters::Window, *const abi::Resources, bool),
    Bookmarks(*const bookmark_window::Window, *const EpubSession),
    Clippings(*const clipping_window::Window, *const abi::Resources),
    End(NonNull<c_void>, *const abi::Resources),
}

pub(super) unsafe fn reader_label(labels: RowLabels, handle: u32) -> *const u8 {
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

// Labels are collected here so that no painter keeps them on its frame.
#[inline(never)]
pub(super) unsafe fn retain(
    shown: &Live,
    kind: Screen,
    empty: bool,
    view: &SceneView,
    rows: &dyn super::list::Rows,
) {
    shown.retain(
        kind as u8,
        empty,
        view.command_count,
        Rows::List(view.commands, rows.replay_labels()),
    );
}
