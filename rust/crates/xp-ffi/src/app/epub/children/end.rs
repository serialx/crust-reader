//! The end owner keeps the four labels and the commands through replay. Only
//! selection and hit publication share the input lock.
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
use super::menu_underlay::RowLabels as Labels;
use super::{
    super::{
        abi::{EndViewPhase as Phase, XpEpubEndView},
        EpubSession, ResourceAccess,
    },
    list::{self as drawing, Drawing, Rows},
};
use crate::app::{abi, scene};
use core::{
    ffi::c_void,
    mem::MaybeUninit,
    ptr::{self, NonNull},
};
use xp_core::i18n::ids::*;
use xp_ui::{
    ffi::{Paint, SceneView},
    reader_chrome::{
        hits, list,
        runtime::{ListRequest, ThemeMode},
    },
    scene::{Command, Error, Rect, Refresh},
};

// SimpleScreenPresentation.cpp checks the size and alignment of SimpleBands.
type BandStorage = MaybeUninit<[u64; 41]>;

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
#[path = "end_navigation.rs"]
mod navigation;
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
pub(in crate::app::epub) use navigation::handoff;
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
pub(super) use navigation::EndNavigation;

struct EndRows<'a> {
    services: &'static abi::Resources,
    leaves: &'static super::super::abi::XpEpubLeaves,
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    owner: NonNull<c_void>,
    frame: &'a XpEpubEndView,
}

impl XpEpubEndView {
    fn uses_bands(&self) -> bool {
        !cfg!(feature = "simple-band-compare") && (cfg!(feature = "band-only") || self.bands != 0)
    }
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
// The handoff before end_close keeps none of these operands.
// The row view stays off the frames of the other label owners.
#[inline(never)]
pub(super) unsafe fn replay_label(
    owner: NonNull<c_void>,
    services: &'static abi::Resources,
    handle: u32,
) -> *const u8 {
    let Some(app) = crate::app::app() else {
        return ptr::null();
    };
    let mut frame = MaybeUninit::zeroed();
    (app.epub.end_view)(owner.as_ptr(), Phase::Rows, frame.as_mut_ptr());
    drawing::data(
        EndRows {
            services,
            leaves: app.epub,
            owner,
            frame: frame.assume_init_ref(),
        }
        .text(handle),
    )
}
impl Rows for EndRows<'_> {
    fn text(&self, h: u32) -> Option<abi::Text> {
        match h {
            list::TITLE => Some(unsafe { self.services.translate(STR_END_OF_BOOK) }),
            list::SUBTITLE => Some(unsafe { self.services.translate(STR_EOB_CONTINUE_WITH) }),
            1..=4 if h <= u32::from(self.frame.count) => Some(self.frame.labels[h as usize - 1]),
            _ => None,
        }
    }

    fn paint_special(&self, command: &Command, _: Rect) -> bool {
        if command.resource != list::FOOTER {
            return false;
        }
        let services = self.services;
        let labels = [STR_BACK, STR_OPEN, STR_DIR_UP, STR_DIR_DOWN]
            .map(|key| unsafe { services.translate_terminated(key) });
        unsafe { services.draw_footer(&labels) };
        true
    }

    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn replay_labels(&self) -> Labels {
        Labels::End(self.owner, self.services)
    }
}

impl list::Resources for EndRows<'_> {
    fn window(&mut self, first: u16, count: u16) -> Result<(), Error> {
        if first
            .checked_add(count)
            .is_some_and(|n| n <= self.frame.count)
        {
            Ok(())
        } else {
            Err(Error::Invalid)
        }
    }
    fn row(&mut self, index: u16) -> Result<list::Row, Error> {
        list::end_row(index, self.frame.count)
    }
    fn width(&mut self, h: u32, font: i32, style: u8) -> Result<i32, Error> {
        drawing::width(self.services, self.text(h), font, style)
    }
    fn height(&mut self, _: u32, _: i32, _: u8, _: u8, _: i16) -> Result<i32, Error> {
        Err(Error::Invalid)
    }
    fn line(&mut self, font: i32) -> Result<i32, Error> {
        drawing::line(self.services, font)
    }
}

impl EpubSession {
    #[inline(never)]
    pub(in crate::app::epub) fn present_end(
        &self,
        access: &ResourceAccess<'_>,
        owner: NonNull<c_void>,
    ) -> bool {
        self.check_resources(access);
        present(self.resources, self.leaves, owner, || {
            self.render_operation(
                access,
                xp_ui::reader::render::Command::Display(Refresh::Fast),
            );
        })
    }
}
// Keep the loan in the caller's frame. Both readers share EndRows::paint.
#[inline(always)]
pub(in crate::app::epub) fn present(
    services: &'static abi::Resources,
    leaves: &'static super::super::abi::XpEpubLeaves,
    owner: NonNull<c_void>,
    display: impl FnOnce(),
) -> bool {
    let mut loan = MaybeUninit::uninit();
    let view = leaves.end_view;
    unsafe { view(owner.as_ptr(), Phase::Snapshot, loan.as_mut_ptr()) };
    // RenderLock excludes teardown and concurrent paints. The owner lends
    // disjoint scratch, keeping visible hits untouched until commit.
    let frame = unsafe { loan.assume_init_mut() };
    let mut hits = hits::Layout::default();
    let mut rows = EndRows {
        services,
        leaves,
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        owner,
        frame,
    };
    let commands = unsafe { &mut *frame.commands.cast::<[Command; 16]>() };
    // The end screen has always kept its short-lived band frame on the stack.
    let mut bands = BandStorage::uninit();
    let result = unsafe { rows.paint(&mut hits, commands, &mut bands) };
    if let Ok(source) = result {
        unsafe {
            view(owner.as_ptr(), Phase::Lock, frame);
            (*frame.state).list.publish(&(*frame.next).list, 0);
            frame.hits.write(hits);
            view(owner.as_ptr(), Phase::Commit, frame);
        }
        if frame.uses_bands() {
            display();
        }
        drop(source);
    } else {
        unsafe { view(owner.as_ptr(), Phase::Reject, frame) };
    }
    frame.uses_bands()
}

/// The reader clears the canvas before this scene. The recorded one has its own clear.
fn clear_canvas(theme: &list::Theme) -> Command {
    Command {
        kind: xp_ui::scene::Kind::Clear as u8,
        rect: theme.screen,
        paint: 1,
        ..Default::default()
    }
}

impl EndRows<'_> {
    unsafe fn paint<'a>(
        &mut self,
        hits: &mut hits::Layout,
        commands: &'a mut [Command; 16],
        _bands: &'a mut BandStorage,
    ) -> Result<scene::Painted<'a>, Error> {
        let services = self.services;
        let physical = &self.leaves.child_drawing;
        let frame = self.frame;
        let theme = &mut *frame.theme;
        physical.sample_theme(services, theme, ThemeMode::List)?;
        let clear = usize::from(frame.uses_bands());
        let request = ListRequest {
            snapshot: &frame.snapshot,
            kind: list::Screen::End,
            theme,
            count: frame.count,
            window_capacity: 4,
            generation: 1,
        };
        let list = request.prepare(&mut commands[clear..], self, &mut *frame.next, hits)?;
        if clear != 0 {
            commands[0] = clear_canvas(theme);
        }
        let view = SceneView {
            commands: commands.as_ptr(),
            text: ptr::null(),
            interactions: ptr::null(),
            generation: 1,
            command_count: list.command_count + clear as u16,
            text_len: 0,
            interaction_count: 0,
            refresh: list.refresh as u8,
            reserved: 0,
        };
        let mut drawing = Drawing {
            rows: self,
            services,
            #[cfg(feature = "app-test")]
            physical,
        };
        let paint = Paint {
            context: ptr::from_mut(&mut drawing).cast(),
            clear: None,
            text: None,
            resource_valid: Some(Drawing::valid),
            resource: Some(Drawing::paint),
        };
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        if frame.uses_bands() {
            let args = drawing::BandResources {
                text: Drawing::label,
                frozen: ptr::null(),
                observed: ptr::null_mut(),
                kind: list::Screen::End,
                flags: 0,
                storage: frame.theme.cast(),
                replay: super::displayed::REPLAY,
                delivery: ptr::null_mut(),
                overlay_count: 0,
                cuts: ptr::null_mut(),
            };
            let scene = xp_ui::scene::Scene {
                commands: &commands[..usize::from(view.command_count)],
                text: &[],
                interactions: &[],
                generation: 1,
                refresh: list.refresh,
            };
            let source = scene::try_bands_with_owner(
                &scene,
                scene::SimpleScreen::ReaderList,
                ptr::from_ref(&args).cast(),
                core::mem::size_of_val(&args),
                &view,
                &paint,
                _bands.as_mut_ptr().cast(),
            )
            .ok_or(Error::Invalid)?;
            super::menu_underlay::retain(
                args.storage,
                list::Screen::End,
                false,
                &view,
                &*drawing.rows,
            );
            return Ok(source);
        }
        if scene::paint(services, &view, &paint) == 0 {
            return Err(Error::Invalid);
        }
        Ok(scene::Painted::buffered())
    }
}
