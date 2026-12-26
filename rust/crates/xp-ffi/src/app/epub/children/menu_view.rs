#![allow(unsafe_code)]
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
use super::menu_underlay::RowLabels as Labels;
use super::{
    list::{self as drawing, Rows},
    menu::Items,
    owned::Menu,
    physical::Physical,
};
use crate::app::{abi, resources::Text};
use xp_core::i18n::ids::*;
use xp_ui::{
    reader::menu_parent::Action,
    reader_chrome::{
        list, menu,
        runtime::{RowSlot, ThemeMode},
    },
    scene::Error,
};

#[derive(Clone, Copy, Default)]
pub(super) struct Toggles {
    pub(super) night: bool,
    pub(super) bluetooth: bool,
    pub(super) frontlight: bool,
}
pub(super) struct MenuRows<'a> {
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    pub(super) owner: Option<&'a Menu>,
    pub(super) services: &'a abi::Resources,
    pub(super) items: &'a Items,
    pub(super) title: &'a Text,
    pub(super) progress: &'a Text,
    pub(super) state: menu::State,
    pub(super) toggles: Toggles,
}
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "simple-band-compare")
))]
#[inline]
pub(super) fn replay_label(menu: &Menu, services: &abi::Resources, handle: u32) -> *const u8 {
    let rows = MenuRows {
        #[cfg(not(feature = "simple-band-compare"))]
        owner: None,
        services,
        items: &menu.items,
        title: &menu.title,
        progress: &menu.progress,
        state: unsafe { (*menu.frame.get()).menu },
        toggles: Toggles::default(),
    };
    drawing::data(rows.text(handle))
}
impl Rows for MenuRows<'_> {
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    fn replay_labels(&self) -> Labels {
        Labels::Menu(
            self.owner.map_or(core::ptr::null(), core::ptr::from_ref),
            self.services,
        )
    }

    fn text(&self, handle: u32) -> Option<abi::Text> {
        match handle {
            list::HEADER => Some(self.title.wire()),
            list::PROGRESS => Some(self.progress.wire()),
            list::EMPTY => Some(abi::Text::from_terminated(b"\0")),
            1..list::HEADER => {
                let (index, slot) = RowSlot::decode(handle)?;
                let index = usize::from(index);
                let action = self.items.actions().get(index)?;
                match slot {
                    RowSlot::Label => {
                        Some(unsafe { self.services.translate(self.items.label(index)?) })
                    }
                    RowSlot::Value => match action {
                        Action::Orientation => [
                            STR_PORTRAIT,
                            STR_LANDSCAPE_CW,
                            STR_INVERTED,
                            STR_LANDSCAPE_CCW,
                        ]
                        .get(usize::from(self.state.orientation))
                        .map(|key| unsafe { self.services.translate(*key) }),
                        Action::Auto => match self.state.page_turn {
                            0 => Some(unsafe { self.services.translate(STR_STATE_OFF) }),
                            1 => Some(abi::Text::from_terminated(b"1\0")),
                            2 => Some(abi::Text::from_terminated(b"3\0")),
                            3 => Some(abi::Text::from_terminated(b"6\0")),
                            4 => Some(abi::Text::from_terminated(b"12\0")),
                            _ => None,
                        },
                        _ => None,
                    },
                    _ => None,
                }
            }
            _ => None,
        }
    }
}
impl list::Resources for MenuRows<'_> {
    fn window(&mut self, _: u16, _: u16) -> Result<(), Error> {
        Ok(())
    }
    fn row(&mut self, index: u16) -> Result<list::Row, Error> {
        let action = self
            .items
            .actions()
            .get(usize::from(index))
            .ok_or(Error::Invalid)?;
        let checked = match action {
            Action::Night => Some(self.toggles.night),
            Action::Bluetooth => Some(self.toggles.bluetooth),
            Action::Frontlight => Some(self.toggles.frontlight),
            _ => None,
        };
        Ok(list::Row {
            label: RowSlot::Label.encode(index),
            value: if matches!(action, Action::Auto | Action::Orientation) {
                RowSlot::Value.encode(index)
            } else {
                0
            },
            toggle: u8::from(checked.is_some()),
            checked: u8::from(checked.unwrap_or(false)),
            ..Default::default()
        })
    }
    fn width(&mut self, handle: u32, font: i32, style: u8) -> Result<i32, Error> {
        drawing::width(self.services, self.text(handle), font, style)
    }
    fn height(
        &mut self,
        handle: u32,
        font: i32,
        style: u8,
        lines: u8,
        width: i16,
    ) -> Result<i32, Error> {
        drawing::height(self.services, self.text(handle), font, style, lines, width)
    }
    fn line(&mut self, font: i32) -> Result<i32, Error> {
        drawing::line(self.services, font)
    }
}
impl Menu {
    /// Caller holds the render lifetime lock and parent's resource guard.
    #[inline(never)]
    pub(super) unsafe fn render(
        &self,
        services: &'static abi::Resources,
        physical: &Physical,
        toggles: Toggles,
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "simple-band-compare")
        ))]
        parent: &super::super::EpubSession,
    ) -> Result<u16, Error> {
        let (snapshot, menu) = self.model.with(|model| (model.list.state, model.menu));
        let frame = unsafe { &mut *self.frame.get() };
        frame.list.forget_source();
        frame.menu = menu;
        let sampled =
            unsafe { physical.sample_theme(services, &mut frame.list.theme, ThemeMode::List) };
        let mut rows = MenuRows {
            #[cfg(all(
                feature = "display-uc8253",
                target_os = "none",
                not(feature = "simple-band-compare")
            ))]
            owner: Some(self),
            services,
            items: &self.items,
            title: &self.title,
            progress: &self.progress,
            state: frame.menu,
            toggles,
        };
        let result = sampled.and_then(|()| unsafe {
            frame.list.paint(
                snapshot,
                list::Screen::Menu,
                services,
                physical,
                &mut rows,
                self.items.actions().len() as u16,
                19,
                true,
            )
        });
        self.model.with(|model| {
            model
                .list
                .painted(result.as_ref().ok().map(|paint| paint.frame))
        });
        if let Ok(prepared) = &result {
            unsafe { (services.refresh)(prepared.list.refresh as u8) };
            #[cfg(all(
                feature = "display-uc8253",
                target_os = "none",
                not(feature = "simple-band-compare")
            ))]
            super::menu_underlay::completed(parent, self, prepared, menu, toggles);
        }
        result.map(|prepared| prepared.list.command_count)
    }
}
