//! Logical operands for a Wi-Fi result that restarts Settings after the visit is destroyed.
use super::*;

pub struct SavedView<M: Memory> {
    state: wifi::State,
    rows: Buffer<VisibleRow, M>,
    mac: [u8; 64],
    saved_footer: bool,
    language: u8,
}

impl<H: Host> Wifi<H> {
    /// Called at exit with the render lock held and a verified receipt for this frame.
    pub fn take_saved_view(&self, used: usize) -> Option<Box<SavedView<H::Memory>>> {
        let frame = unsafe { &mut *self.frame() };
        let commands = frame.commands.as_slice().get(..used)?;
        let out = alloc::alloc::Layout::new::<SavedView<H::Memory>>();
        let raw = unsafe { alloc::alloc::alloc(out).cast::<SavedView<H::Memory>>() };
        if raw.is_null() {
            return None;
        }
        unsafe {
            raw.write(SavedView {
                state: frame.state,
                rows: core::mem::take(&mut frame.rows),
                mac: (*self.owned()).mac,
                saved_footer: commands
                    .iter()
                    .any(|c| c.resource == wifi_view::SAVED_FOOTER),
                language: frame.language,
            });
            Some(Box::from_raw(raw))
        }
    }

    /// This temporary owner provides text measurements and paint bindings without entering the radio activity.
    pub fn rebuild_saved_view(
        &self,
        saved: &SavedView<H::Memory>,
        text: &PresentedText,
        commands: &mut [Command],
    ) -> Option<usize> {
        let (mut layout, _) = self.layout();
        layout.language = saved.language;
        layout.base.flags = saved.saved_footer.into();
        let frame = unsafe { &mut *self.frame() };
        let owned = unsafe { &mut *self.owned() };
        frame.language = saved.language;
        owned.mac = saved.mac;
        owned.ip = text.ip;
        owned.error = text.error;
        owned
            .selected
            .try_assign(text.selected.split(|b| *b == 0).next()?)
            .ok()?;
        frame
            .text
            .try_reserve(owned.selected.len().checked_add(17)?.max(38))
            .ok()?;
        frame.rows.try_reserve(saved.rows.as_slice().len()).ok()?;
        for row in saved.rows.as_slice() {
            frame.rows.try_push(*row).ok()?;
        }
        let (used, _) = wifi_view::build(
            commands,
            &saved.state,
            &layout,
            &mut view::View { owner: self },
            &mut ListState::default(),
            &mut wifi_view::Hits::default(),
        )
        .ok()?;
        Some(used)
    }
}
