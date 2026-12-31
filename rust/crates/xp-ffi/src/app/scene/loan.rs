// SAFETY(unsafe_code): The render lock protects synchronous callbacks and target pixels.
// The canvas borrows the live renderer. No callback table or target outlives submission.
use crate::app::{abi, resources::Label};
use core::{ffi::c_void, marker::PhantomData};
use xp_core::glyph::{GlyphTarget, Surface};
use xp_ui::{
    ffi::{Paint, SceneView},
    scene::{Command, Rect, Refresh},
    settings::root::Resources,
};

pub(in crate::app) trait Painter {
    fn valid(&self, handle: u32, generation: u32) -> bool;
    fn paint(&mut self, target: PaintTarget<'_>, command: &Command, clip: Rect);
}

impl<R: Resources> Painter for R {
    fn valid(&self, handle: u32, generation: u32) -> bool {
        Resources::valid(self, handle, generation)
    }

    fn paint(&mut self, _: PaintTarget<'_>, command: &Command, clip: Rect) {
        Resources::paint(self, command, clip)
    }
}

pub(in crate::app) struct Binding<'a> {
    table: Paint,
    loan: PhantomData<&'a mut ()>,
}

impl<'a> Binding<'a> {
    pub(in crate::app) fn new<R: Painter>(painter: &'a mut R) -> Self {
        // SAFETY: the table and its context are created together. Submission
        // calls the same R on this thread, sequentially, with a live command.
        unsafe extern "C" fn valid<R: Painter>(p: *mut c_void, h: u32, g: u32) -> u8 {
            // SAFETY: The binding keeps the same R live through this call.
            unsafe { &*p.cast::<R>() }.valid(h, g).into()
        }
        unsafe extern "C" fn paint<R: Painter>(
            p: *mut c_void,
            target: *const GlyphTarget,
            c: *const Command,
            clip: Rect,
        ) {
            // SAFETY: Submission lends a live command to the matching exclusive R.
            unsafe { (&mut *p.cast::<R>()).paint(PaintTarget(target.as_ref()), &*c, clip) };
        }
        Self {
            table: Paint {
                context: core::ptr::from_mut(painter).cast(),
                clear: None,
                text: None,
                resource_valid: Some(valid::<R>),
                resource: Some(paint::<R>),
            },
            loan: PhantomData,
        }
    }
}

/// Not Copy. Only the bitmap resource takes a mutable pixel slice. Text and
/// header leaves may instead ask the platform to paint into the current strip.
pub(in crate::app) struct PaintTarget<'a>(Option<&'a GlyphTarget>);

impl PaintTarget<'_> {
    #[inline(always)]
    pub(in crate::app) fn qr(self, modules: &[u8], side: u8, rect: Rect) {
        let Some(target) = self.0 else { return };
        if target.buffer.is_null() || !target.valid() {
            return;
        }
        // SAFETY: submission lends the current validated target exclusively for
        // the duration of this callback, including both planes when paired.
        let mut surface = unsafe {
            let buffer = core::slice::from_raw_parts_mut(target.buffer, target.buffer_len as usize);
            Surface::from_validated(target, buffer)
        };
        xp_core::assets::paint_qr(
            &mut surface,
            modules,
            side,
            [rect.x.into(), rect.y.into(), rect.w.into(), rect.h.into()],
        );
    }
}

#[derive(Clone, Copy)]
pub(in crate::app) struct Canvas<'a>(pub(in crate::app) &'a abi::Resources);

impl Canvas<'_> {
    pub(in crate::app) fn text(self, command: &Command, clip: Rect, label: Label<'_>) {
        // SAFETY: The synchronous draw borrows both the command and terminated label.
        unsafe { self.0.draw_text(command, clip, label.wire()) }
    }
    pub(in crate::app) fn height(
        self,
        label: Label<'_>,
        font: i32,
        width: i16,
        style: u8,
        lines: u8,
    ) -> i16 {
        // SAFETY: Measurement consumes the label during the live font loan.
        unsafe {
            self.0
                .wrapped_height(label.wire(), font, width, style, lines)
        }
    }
    pub(in crate::app) fn footer(self, labels: &[abi::TerminatedText; 4]) {
        // SAFETY: Each label is static and the array is borrowed synchronously.
        unsafe { self.0.draw_footer(labels) }
    }
    pub(in crate::app) fn refresh(self, refresh: Refresh) {
        let services = self.0;
        // SAFETY: The current scene has been published under the render lock.
        unsafe { (services.refresh)(refresh as u8) }
    }
    #[inline(always)]
    pub(in crate::app) fn submit<R: Painter>(self, painter: &mut R, commands: &[Command]) -> bool {
        let binding = Binding::new(painter);
        let Ok(command_count) = commands.len().try_into() else {
            return false;
        };
        let view = SceneView {
            commands: commands.as_ptr(),
            text: core::ptr::null(),
            interactions: core::ptr::null(),
            generation: 1,
            command_count,
            text_len: 0,
            interaction_count: 0,
            refresh: Refresh::None as u8,
            reserved: 0,
        };
        // SAFETY: commands, table and the matching painter all outlive this call.
        unsafe { crate::app::scene::paint(self.0, &view, &binding.table) != 0 }
    }
}
