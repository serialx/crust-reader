//! The end page that stays on the panel while the next screen opens. A popup reads the names of
//! the next books again, because the finished book can have moved in the meantime.
use super::*;
use crate::app::{
    epub::{
        abi::XpEpubLeaves,
        children::{
            commands::Commands,
            displayed::Rebuild,
            list_navigation::{forget_kept, install, Navigation},
            menu_underlay::deliver_navigation,
            owned::{allocate, ListFrame},
        },
        option_popup::current_source,
    },
    resources::Text,
};
use core::ffi::{c_char, CStr};
use xp_ui::reader_chrome::ListModel;

extern "C" {
    /// Read up to three names after `current`. A negative count is a failed read and lends none.
    fn xp_native_next_labels(
        folder: *const c_char,
        current: *const c_char,
        labels: *mut *mut c_char,
    ) -> i32;
    fn xp_native_next_label_free(label: *mut c_char);
}

pub(in crate::app::epub::children) struct EndNavigation {
    /// The folder and the file name of the finished book, with a NUL after each.
    book: Text,
    name: usize,
    selection: ListModel,
    services: &'static abi::Resources,
    leaves: &'static XpEpubLeaves,
}

/// Keep the shown end page before its owner closes. Its frame must not count for the other exits.
#[inline(never)]
pub(in crate::app::epub) fn handoff(
    owner: NonNull<c_void>,
    services: &'static abi::Resources,
    leaves: &'static XpEpubLeaves,
) {
    unsafe {
        let mut view = MaybeUninit::<XpEpubEndView>::zeroed();
        (leaves.end_view)(owner.as_ptr(), Phase::Keep, view.as_mut_ptr());
        let view = view.assume_init_ref();
        let slot = view.theme.cast_const().cast();
        if current_source() != slot {
            return;
        }
        let path = view.labels[0].bytes().unwrap_or_default();
        let (folder, name) = match path.iter().rposition(|&byte| byte == b'/') {
            None | Some(0) => (&b"/"[..], path.strip_prefix(b"/").unwrap_or(path)),
            Some(at) => (&path[..at], &path[at + 1..]),
        };
        let mut book = Text::default();
        if book.assign_parts(&[folder, b"\0", name]).is_err() {
            return forget_kept();
        }
        install(
            slot,
            Navigation::End(EndNavigation {
                book,
                name: folder.len() + 1,
                selection: *view.next,
                services,
                leaves,
            }),
        );
    }
}

/// The names of the next books, without their extension.
#[derive(Default)]
struct Names([Option<NonNull<c_char>>; 3]);
impl Drop for Names {
    fn drop(&mut self) {
        for name in self.0.iter().flatten() {
            unsafe { xp_native_next_label_free(name.as_ptr()) };
        }
    }
}

/// The scratch of one rebuild stays off the stack of the popup.
struct Scratch {
    names: Names,
    view: XpEpubEndView,
    frame: ListFrame,
}

impl EndNavigation {
    /// Lend the list to `delivery`. `commands` is the length of the shown scene.
    // Its frame must not count for the other kept lists.
    #[inline(never)]
    pub(in crate::app::epub::children) unsafe fn rows(
        &self,
        commands: u16,
        delivery: &mut Rebuild<'_>,
    ) -> Option<bool> {
        let mut scratch = allocate(|out: *mut Scratch| {
            (&raw mut (*out).names).write(Names::default());
            (&raw mut (*out).view).write_bytes(0, 1);
            ListFrame::initialize(&raw mut (*out).frame, 0);
        })?;
        let Scratch { names, view, frame } = &mut *scratch;
        let book = self.book.bytes().as_ptr().cast::<c_char>();
        let count = xp_native_next_labels(book, book.add(self.name), names.0.as_mut_ptr().cast());
        let count = usize::try_from(count).ok()?;
        for (label, name) in view.labels.iter_mut().zip(names.0.iter().flatten()) {
            *label = abi::Text::from_terminated(CStr::from_ptr(name.as_ptr()).to_bytes_with_nul());
        }
        if count != 0 {
            view.labels[count] = self.services.translate(STR_EOB_HOME);
            view.count = count as u16 + 1;
        }
        let mut rows = EndRows {
            services: self.services,
            leaves: self.leaves,
            owner: NonNull::dangling(),
            frame: view,
        };
        frame.commands = Commands::fixed(16);
        if !frame.commands.recover(self.services) {
            return None;
        }
        let drawing = &self.leaves.child_drawing;
        drawing
            .sample_theme(self.services, &mut frame.theme, ThemeMode::List)
            .ok()?;
        let list = ListRequest {
            snapshot: &self.selection,
            kind: list::Screen::End,
            theme: &frame.theme,
            count: rows.frame.count,
            window_capacity: 4,
            generation: 1,
        }
        .prepare(
            &mut frame.commands.as_mut_slice()[1..],
            &mut rows,
            &mut frame.next,
            &mut frame.next_hits,
        )
        .ok()?;
        frame.commands.as_mut_slice()[0] = clear_canvas(&frame.theme);
        let count = list.command_count + 1;
        Some(
            count == commands
                && deliver_navigation(
                    frame,
                    count,
                    &mut rows,
                    self.services,
                    list::Screen::End,
                    delivery,
                ),
        )
    }
}
