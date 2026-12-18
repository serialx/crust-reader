//! The viewer keeps the original selection until a replacement has reached the panel.
use super::{
    abi,
    alloc::vec::Vec,
    dialog,
    files::{
        split,
        storage::{self, File, Storage},
    },
    image_path,
    resources::Text,
    App,
};
use xp_ui::{
    boot::{self, ImageAction, ImageRetry, ImageState},
    model::{EffectKind, Input, BACK},
    runtime::SceneGate,
};

mod cover;
#[cfg(not(feature = "app-test"))]
pub(super) mod device;

// The factory can fail before the parent starts waiting. Once constructed,
// a refusal to adopt the child instead runs the cancellation continuation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Confirmation {
    Unavailable,
    Rejected,
    Pending,
}

fn confirm(app: &App, path: &[u8], created: impl FnOnce()) -> Confirmation {
    use xp_core::i18n::ids::STR_SET_SLEEP_COVER_CONFIRM;
    let descriptor = dialog::Launch {
        heading: unsafe {
            app.resources
                .translate_terminated(STR_SET_SLEEP_COVER_CONFIRM)
        }
        .text(),
        body: abi::Text::from_bytes(split(path).1),
        // XP_DIALOG_CONFIRMATION, default labels, no interval.
        ..unsafe { core::mem::zeroed() }
    };
    let launch = abi::Launch::new(abi::DIALOG, abi::LaunchPayload::Dialog(&descriptor));
    let object = unsafe { (app.legacy.create)(&launch) };
    if object.is_null() {
        return Confirmation::Unavailable;
    }
    created();
    if unsafe { dialog::xp_app_dialog_push(object) } == 0 {
        unsafe { (app.legacy.destroy)(object) };
        return Confirmation::Rejected;
    }
    Confirmation::Pending
}

#[derive(Default)]
struct Siblings {
    names: Vec<Text>,
    order: Vec<*const u8>,
}

impl Siblings {
    fn scan(io: &impl Storage, path: &[u8]) -> Option<Self> {
        let directory = Text::copy(split(path).0).ok()?;
        let mut dir = io.open(directory.bytes())?;
        if !dir.directory() {
            return None;
        }
        let mut buf = storage::scratch()?;
        let mut names = Vec::new();
        let mut count = 0;
        // Preserve the two directory passes, including a partial first pass
        // on a read error. Files has a different retry and filtering policy.
        for collect in [false, true] {
            while let Some(entry) = dir.next() {
                if entry.directory() {
                    continue;
                }
                let len = entry.name(&mut buf);
                let name = buf.get(..len)?;
                if name.starts_with(b".") || !image_path(name) {
                    continue;
                }
                if collect {
                    names.try_reserve(1).ok()?;
                    names.push(Text::copy(name).ok()?);
                } else {
                    count += 1;
                }
            }
            if !collect {
                dir.rewind();
                names.try_reserve_exact(count).ok()?;
            }
        }
        drop(dir);
        let order = storage::ordered_names(io, &names)?;
        Some(Self { names, order })
    }

    fn get(&self, index: i32) -> Option<&[u8]> {
        let p = *self.order.get(index as usize)?;
        // The sorter only permutes pointers. The immutable texts keep each
        // NUL-terminated allocation live for the whole visit.
        Some(unsafe { core::ffi::CStr::from_ptr(p.cast()).to_bytes() })
    }

    fn select(&self, path: &[u8]) -> ImageState {
        let name = split(path).1;
        let count = self.names.len() as i32;
        ImageState {
            selected: (0..count)
                .find(|&i| self.get(i) == Some(name))
                .unwrap_or(-1),
            count,
            ..ImageState::default()
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Stay,
    Back,
    Repaint,
    Reload,
    Sibling { restore_on_failure: bool },
    Confirm,
    Save,
}

#[derive(Default)]
struct Model {
    gate: SceneGate,
    image: ImageState,
    retry: ImageRetry,
}

impl Model {
    fn input(&mut self, input: &Input, bands: bool, long_press: impl FnOnce() -> bool) -> Action {
        if self.gate.needs_input() {
            let admission = self.gate.input(input);
            if self.gate.failed() && input.released & BACK != 0 {
                return Action::Back;
            }
            if admission.retry {
                return Action::Repaint;
            }
            if admission.consume {
                return Action::Stay;
            }
        }
        let held = long_press();
        if !boot::image_interest(input.now_ms, held).due(input) {
            return Action::Stay;
        }
        let effect = boot::image_update(
            &mut self.image,
            input,
            held,
            bands.then_some(&mut self.retry),
        );
        match effect.kind {
            k if k == EffectKind::Cancel as u8 => Action::Back,
            k if k == EffectKind::Activate as u8 => {
                if effect.value == ImageAction::RetryCover as i32 {
                    self.retry.cover = 0;
                    Action::Save
                } else {
                    Action::Confirm
                }
            }
            k if k == EffectKind::Scroll as u8 => {
                if effect.value == ImageAction::Reload as i32 {
                    Action::Reload
                } else {
                    Action::Sibling {
                        restore_on_failure: effect.value == ImageAction::SelectSibling as i32,
                    }
                }
            }
            _ => Action::Stay,
        }
    }
}

struct Visit {
    path: Text,
    siblings: Siblings,
    model: Model,
    displayed: i32,
    hints: u8,
}

impl Visit {
    // Instantiate the visit and receipt together. Only a successful allocation
    // consumes the path, so a second attempt can use the same bytes.
    fn admit<T>(
        path: &[u8],
        bands: bool,
        release_fonts: impl FnOnce(),
        mut allocate: impl FnMut(&mut Text) -> Option<T>,
    ) -> Option<T> {
        let mut name = Text::copy(path).ok()?;
        allocate(&mut name).or_else(|| {
            if !bands {
                return None;
            }
            release_fonts();
            allocate(&mut name)
        })
    }

    unsafe fn init(out: *mut Self, name: &mut Text) {
        (&raw mut (*out).path).write(core::mem::take(name));
        (&raw mut (*out).siblings).write(Siblings::default());
        (&raw mut (*out).model).write(Model {
            image: ImageState {
                selected: -1,
                ..Default::default()
            },
            retry: ImageRetry {
                index: -1,
                ..Default::default()
            },
            ..Default::default()
        });
        (&raw mut (*out).displayed).write(-1);
        (&raw mut (*out).hints).write(0);
    }

    #[cfg(test)]
    fn launch(
        path: &[u8],
        bands: bool,
        release_fonts: impl FnOnce(),
    ) -> Option<super::alloc::boxed::Box<Self>> {
        Self::admit(path, bands, release_fonts, |name| unsafe {
            super::stable_owner::allocate(|out| Self::init(out, name))
        })
    }

    fn enter(&mut self, io: &impl Storage, overlay: bool) {
        if self.siblings.names.is_empty() && !self.path.is_empty() {
            self.siblings = Siblings::scan(io, self.path.bytes()).unwrap_or_default();
            self.model.image = self.siblings.select(self.path.bytes());
        }
        self.update_cover(overlay);
    }

    fn update_cover(&mut self, overlay: bool) {
        self.model.image.can_set_cover =
            u8::from(cover::Cover::for_image(self.path.bytes(), overlay).is_some());
    }

    fn commit_image(&mut self) {
        self.displayed = self.model.image.selected;
        self.hints = boot::image_hints(&self.model.image);
        self.model.retry = ImageRetry {
            index: -1,
            committed: 1,
            ..Default::default()
        };
    }

    // Keep the old path alive while the loading popup borrows the outgoing image.
    fn sibling(
        &mut self,
        restore: bool,
        overlay: bool,
        paint: impl FnOnce(&mut Self, Option<(&[u8], u8)>) -> bool,
        recover: impl FnOnce(&mut Self),
    ) {
        let requested = self.model.image.selected;
        let path = self
            .siblings
            .get(requested)
            .and_then(|name| storage::join(split(self.path.bytes()).0, name));
        let Some(path) = path else {
            self.model.image.selected = self.displayed;
            return;
        };
        let old = core::mem::replace(&mut self.path, path);
        self.update_cover(overlay);
        let shown = paint(self, restore.then_some((old.bytes(), self.hints)));
        if !restore || self.model.retry.current == 0 {
            return;
        }
        self.path = old;
        self.model.image.selected = self.displayed;
        self.update_cover(overlay);
        if shown {
            recover(self);
        }
        self.model.retry.committed = 1;
        self.model.retry.index = requested;
        self.model.retry.current = 1;
    }
}

#[cfg(test)]
mod tests;

// A failed outgoing popup is retried once before abandoning this sequence.
// Recovery redraws the old image only if a previous step changed the panel.
#[derive(Default)]
struct Progress {
    refused: bool,
    presented: bool,
}
impl Progress {
    fn submit(&mut self, mut draw: impl FnMut() -> bool, release: impl FnOnce()) -> bool {
        if self.refused {
            return false;
        }
        if !draw() {
            release();
            self.refused = !draw();
        }
        self.presented |= !self.refused;
        !self.refused
    }
}
