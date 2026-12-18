//! One directory visit, including the interval while a child owns input.
//! The caller holds the render lock for row replacement and replay handoff.
use super::alloc::{boxed::Box, vec::Vec};
use super::{
    abi, clippings_facade, dialog, keyboard,
    resources::Text,
    row_presenter::{Commands, Model},
    stable_owner::allocate,
    ActivityResult, App, Owner, Services,
};
use core::mem;
use storage::{join, File, Rows, Scratch, Storage, LIMIT};
use xp_core::utf8;
use xp_ui::{
    home::{
        file::{self, Facts, State},
        hits,
    },
    model::{self, Effect, Input},
};

#[cfg(not(feature = "app-test"))]
pub(super) mod device;
#[cfg(test)]
pub(super) mod options;
pub(in crate::app) mod presentation;
pub(super) mod storage;
#[cfg(test)]
pub(super) mod tests;

const CANCEL: u8 = model::EffectKind::Cancel as u8;
const DELETE: u8 = 11;
const RENAMED: u8 = 12;

pub enum Launch<'a> {
    Books(&'a [u8]),
    PickFirmware,
}

pub enum Child<'a> {
    Confirm { subject: &'a [u8] },
    Keyboard { initial: &'a [u8], maximum: usize },
}

impl Child<'_> {
    /// The launch factory copies the borrowed strings before returning.
    pub fn push(self) -> bool {
        use xp_core::i18n::ids::{STR_DELETE_ITEM_CONFIRM, STR_RENAME};
        let Some(app) = super::app() else {
            return false;
        };
        let translate = |id| unsafe { app.resources.translate_terminated(id) }.text();
        match self {
            Child::Keyboard { initial, maximum } => keyboard::launch(&keyboard::Launch {
                title: translate(STR_RENAME),
                initial: abi::Text::from_bytes(initial),
                maximum,
                input_type: 0, // InputType::Text
            }),
            Child::Confirm { subject } => {
                // XP_DIALOG_CONFIRMATION is zero. All unused fields are scalar
                // values or empty spans, as in ConfirmationActivity::launch.
                let descriptor = dialog::Launch {
                    heading: translate(STR_DELETE_ITEM_CONFIRM),
                    body: abi::Text::from_bytes(subject),
                    ..unsafe { mem::zeroed() }
                };
                let launch = abi::Launch::new(abi::DIALOG, abi::LaunchPayload::Dialog(&descriptor));
                let Some(object) = core::ptr::NonNull::new(unsafe { (app.legacy.create)(&launch) })
                else {
                    return false;
                };
                // Activity::startActivityForResult refreshes on rejected adoption
                // only, after the unadopted wrapper has been destroyed.
                if unsafe { dialog::xp_app_dialog_push(object.as_ptr()) } == 0 {
                    unsafe { (app.legacy.destroy)(object.as_ptr()) };
                    app.request(false);
                    return false;
                }
                true
            }
        }
    }
}

enum Pending {
    Delete(Text),
    Rename {
        source: Text,
        entry_start: usize,
        extension_start: usize,
    },
}

pub enum Route {
    Stay,
    Refresh,
    Home,
    Read(Text),
    Firmware(Option<Text>),
}

pub struct Session<R> {
    model: Model<State, hits::Layout, R>,
    directory: Text,
    rows: Rows,
    scratch: Option<Box<Scratch>>,
    pending: Option<Pending>,
    prewarmed: Option<usize>,
    commands: Commands,
    completed: Option<presentation::Completed<R>>,
}

// The host serializes visits. The firmware presenter must guard row access
// across tasks before enabling this shell on a board.
#[cfg(test)]
struct Owned<R, H> {
    visit: core::cell::RefCell<Box<Session<R>>>,
    host: H,
}

#[cfg(test)]
impl<R, H> Owned<R, H>
where
    Self: super::Session + 'static,
{
    fn new(visit: Box<Session<R>>, host: H) -> Option<Owner> {
        // Initialize the separate, checked shell after the visit allocation.
        unsafe {
            Owner::session(|out: *mut Self| {
                (&raw mut (*out).visit).write(core::cell::RefCell::new(visit));
                (&raw mut (*out).host).write(host);
            })
        }
    }
}

pub(super) fn split(path: &[u8]) -> (&[u8], &[u8]) {
    match path.iter().rposition(|&c| c == b'/') {
        Some(i) => (&path[..i.max(1)], &path[i + 1..]),
        None => (b"/", path),
    }
}

fn composed(raw: &[u8]) -> Option<Text> {
    let mut text = Text::copy(raw).ok()?;
    if !utf8::may_compose(raw) {
        return Some(text);
    }
    text.clear();
    let mut ok = true;
    utf8::compose(raw, &mut |s| ok = ok && text.append(s).is_ok(), &mut |_| {
        true
    });
    ok.then_some(text)
}

impl<R: Copy + Eq> Session<R> {
    /// Keep the separate checked owner allocation after the activity allocation.
    /// The firmware picker aborts only at the first boundary.
    pub fn launch<T>(launch: Launch<'_>, own: impl FnOnce(Box<Self>) -> Option<T>) -> Option<T> {
        let mut directory = Text::default();
        if let Launch::Books(path) = launch {
            if !matches!(path, b"" | b"/") {
                directory.assign(path).ok()?;
            }
        }
        let picker = matches!(launch, Launch::PickFirmware);
        // Initialize every field without a fallible operation inside allocate.
        let visit = unsafe {
            allocate(|p: *mut Self| {
                (&raw mut (*p).model).write(Model::new(State::new(0, picker)));
                (&raw mut (*p).directory).write(directory);
                (&raw mut (*p).rows).write(Rows::default());
                (&raw mut (*p).scratch).write(None);
                (&raw mut (*p).pending).write(None);
                (&raw mut (*p).prewarmed).write(None);
                (&raw mut (*p).commands).write(Commands::default());
                (&raw mut (*p).completed).write(None);
            })
        };
        match (visit, launch) {
            (Some(visit), _) => own(visit),
            (None, Launch::Books(_)) => None,
            // Match make_unique on picker allocation failure. Keep the
            // unwinding host probe observable through catch_unwind.
            #[cfg(not(feature = "app-test"))]
            (None, Launch::PickFirmware) => unsafe { crate::abort() },
            #[cfg(feature = "app-test")]
            (None, Launch::PickFirmware) => panic!("firmware picker allocation failed"),
        }
    }

    fn path(&self) -> &[u8] {
        if self.directory.is_empty() {
            b"/"
        } else {
            self.directory.bytes()
        }
    }

    pub fn enter(&mut self, io: &impl Storage) {
        self.scratch = storage::scratch();
        if self.scratch.is_none() {
            return;
        }
        // Keep the initial probe alive through the second open and directory pass.
        let probe = io.open(self.path());
        match probe.as_ref() {
            None => self.directory.clear(),
            Some(file) if !file.directory() => {
                let old = mem::take(&mut self.directory);
                let (folder, entry) = split(old.bytes());
                if self.directory.assign(folder).is_ok() {
                    self.reload(io, 0, entry);
                }
                return;
            }
            Some(_) => {}
        }
        self.scan(io);
    }

    fn scan(&mut self, io: &impl Storage) {
        self.model.changed();
        self.completed = None;
        self.rows = Rows::default();
        self.prewarmed = None;
        let path = if self.directory.is_empty() {
            b"/"
        } else {
            self.directory.bytes()
        };
        if let Some(buf) = self.scratch.as_deref_mut() {
            self.rows = Rows::scan(io, path, self.model.state.picker != 0, buf).unwrap_or_default();
        }
    }

    fn reload(&mut self, io: &impl Storage, reason: u8, select: &[u8]) {
        self.scan(io);
        let selected = if select.is_empty() {
            0
        } else {
            self.rows.find(select)
        };
        self.model
            .state
            .loaded(reason, selected, self.rows.len() as u16);
    }

    fn selected(&self) -> Option<&[u8]> {
        self.rows.get(self.model.state.list.selected as usize)
    }

    fn facts(&self) -> Facts {
        Facts {
            count: self.rows.len() as u16,
            root: u8::from(self.path() == b"/"),
            directory: u8::from(self.selected().is_some_and(|s| s.ends_with(b"/"))),
            ..Facts::default()
        }
    }

    #[cfg(test)]
    pub fn update(
        &mut self,
        input: Input,
        touch: bool,
        long_confirm: bool,
        long_touch: bool,
        gesture: (i16, i16),
    ) -> file::Update {
        let root = self.path() == b"/";
        Self::update_model(
            &mut self.model,
            &self.rows,
            root,
            input,
            touch,
            long_confirm,
            long_touch,
            gesture,
        )
    }

    fn update_model(
        model: &mut Model<State, hits::Layout, R>,
        rows: &Rows,
        root: bool,
        mut input: Input,
        touch: bool,
        long_confirm: bool,
        long_touch: bool,
        gesture: (i16, i16),
    ) -> file::Update {
        let mut facts = Facts {
            count: rows.len() as u16,
            root: root.into(),
            directory: rows
                .get(model.state.list.selected as usize)
                .is_some_and(|s| s.ends_with(b"/"))
                .into(),
            ..Facts::default()
        };
        facts.touch = touch.into();
        if model.gate.needs_input() {
            let admission = model.gate.input(&input);
            if admission.consume {
                let mut update = if model.gate.failed() && input.released & model::BACK != 0 {
                    let back = Input {
                        released: model::BACK,
                        held_ms: input.held_ms,
                        ..Input::default()
                    };
                    model.state.update_bound(back, facts)
                } else {
                    file::Update::default()
                };
                update.effect.invalidate |= u8::from(admission.retry);
                update.consumed = 1;
                return update;
            }
        }
        let long_confirm = model.state.picker == 0 && long_confirm;
        let long_touch = model.hits().is_some() && long_touch;
        if !long_confirm && !long_touch && !model.state.interest(input.now_ms).due(&input) {
            return file::Update::default();
        }
        facts.long_confirm = long_confirm.into();
        facts.long_touch = long_touch.into();
        let alternate = long_touch || input.swipe == model::SWIPE_LEFT;
        if model.hits().is_some() && (input.touch_flags != 0 || alternate) {
            let (x, y) = if alternate {
                gesture
            } else {
                (input.touch_x, input.touch_y)
            };
            if let Some(hit) = model.hits().and_then(|hits| hits.hit(x, y)) {
                input.action = hit.action;
                input.value = hit.value;
            } else {
                facts.long_touch = 0;
            }
        }
        facts.touch_directory = u8::from(
            input.action == 1
                && rows
                    .get(input.value as usize)
                    .is_some_and(|s| s.ends_with(b"/")),
        );
        let update = model.state.update_bound(input, facts);
        if update.effect.invalidate != 0 && update.effect.kind != file::OPTIONS {
            model.changed();
        }
        update
    }

    #[cfg(test)]
    pub fn dispatch(
        &mut self,
        io: &impl Storage,
        popup: &mut impl presentation::Popup<R>,
        effect: Effect,
    ) -> Option<Route> {
        match effect.kind {
            file::OPTIONS => {
                self.show_options(popup)?;
                Some(Route::Refresh)
            }
            DELETE => self.choose(io, presentation::Action::Delete),
            _ => self.navigate(io, effect),
        }
    }

    pub fn choose(&mut self, io: &impl Storage, action: presentation::Action) -> Option<Route> {
        if action == presentation::Action::Open {
            return self.navigate(io, self.activate());
        }
        self.start_child(action, |child| child.push())?;
        Some(Route::Stay)
    }

    fn navigate(&mut self, io: &impl Storage, effect: Effect) -> Option<Route> {
        match effect.kind {
            file::HOME => return Some(Route::Home),
            CANCEL => return Some(Route::Firmware(None)),
            file::PICK => {
                return Some(Route::Firmware(Some(join(
                    self.path(),
                    self.rows.get(effect.value as usize)?,
                )?)))
            }
            file::ROOT => {
                self.directory.clear();
                self.reload(io, file::ROOT, b"");
            }
            file::PARENT => {
                let (parent, name) = split(self.path());
                let mut entry = Text::default();
                entry.assign_parts(&[name, b"/"]).ok()?;
                self.directory = Text::copy(parent).ok()?;
                self.reload(io, file::PARENT, entry.bytes());
            }
            file::OPEN | file::DIRECTORY if self.model.gate.failed() => {}
            file::OPEN | file::DIRECTORY => {
                let name = self.rows.get(effect.value as usize)?;
                if effect.kind == file::OPEN {
                    return Some(Route::Read(join(self.path(), name)?));
                }
                self.directory = join(self.path(), name.strip_suffix(b"/")?)?;
                self.reload(io, file::DIRECTORY, b"");
            }
            _ => return Some(Route::Stay),
        }
        Some(Route::Refresh)
    }

    fn start_child(
        &mut self,
        action: presentation::Action,
        push: impl FnOnce(Child<'_>) -> bool,
    ) -> Option<()> {
        use presentation::Action;
        if self.pending.is_some() || self.model.state.picker != 0 {
            return None;
        }
        let entry = self.selected()?;
        let source = join(self.path(), entry)?;
        let pending = match action {
            Action::Open => return None,
            Action::Delete => {
                let subject = composed(entry)?;
                if !push(Child::Confirm {
                    subject: subject.bytes(),
                }) {
                    return None;
                }
                Pending::Delete(source)
            }
            Action::Rename => {
                if entry.ends_with(b"/") {
                    return None;
                }
                let dot = entry.iter().rposition(|&c| c == b'.')?;
                let maximum = LIMIT.checked_sub(entry.len() - dot + 1)?;
                let initial = composed(&entry[..dot])?;
                if !push(Child::Keyboard {
                    initial: initial.bytes(),
                    maximum,
                }) {
                    return None;
                }
                let entry_start = source.bytes().len() - entry.len();
                Pending::Rename {
                    source,
                    entry_start,
                    extension_start: entry_start + dot,
                }
            }
        };
        self.pending = Some(pending);
        Some(())
    }

    pub fn failed_push(&mut self) {
        self.pending = None;
    }

    #[cfg(test)]
    pub fn returned(&mut self, app: &App, io: &impl Storage, result: ActivityResult) {
        if let Some(reload) = complete(&mut self.pending, self.scratch.as_deref_mut(), io, result) {
            let guard = app.render_lock();
            self.apply(io, reload);
            drop(guard);
            app.request(true);
        }
    }

    #[cfg(test)]
    fn dialog_returned(
        &mut self,
        io: &impl Storage,
        result: Option<dialog::Result>,
    ) -> Option<Reload> {
        delete(&mut self.pending, self.scratch.as_deref_mut(), io, result)
    }

    #[cfg(test)]
    fn keyboard_returned(&mut self, io: &impl Storage, stem: Option<&[u8]>) -> Option<Reload> {
        rename(&mut self.pending, io, stem)
    }

    /// Apply only after acquiring the render lock. The caller requests an
    /// immediate update after releasing it, never on a failed transaction.
    pub fn apply(&mut self, io: &impl Storage, result: Reload) {
        match result {
            Reload::Deleted => self.reload(io, DELETE, b""),
            Reload::Renamed(name) => self.reload(io, RENAMED, name.bytes()),
        }
    }
}

// Child completion runs on the loop task. Only the pending action and its
// scratch are exclusive here. Visible rows can still be used by the renderer.
fn complete(
    pending: &mut Option<Pending>,
    scratch: Option<&mut Scratch>,
    io: &impl Storage,
    result: ActivityResult,
) -> Option<Reload> {
    match result {
        ActivityResult::Dialog(r) => delete(pending, scratch, io, r),
        ActivityResult::Keyboard(r) => {
            rename(pending, io, r.as_ref().and_then(keyboard::Result::text))
        }
        _ => None,
    }
}

fn delete(
    pending: &mut Option<Pending>,
    scratch: Option<&mut Scratch>,
    io: &impl Storage,
    result: Option<dialog::Result>,
) -> Option<Reload> {
    if !matches!(pending, Some(Pending::Delete(_))) {
        return None;
    }
    let Pending::Delete(source) = pending.take()? else {
        return None;
    };
    if !matches!(result, Some(dialog::Result::Confirmed(_))) {
        return None;
    }
    storage::delete(io, source, scratch?)?;
    Some(Reload::Deleted)
}

fn rename(pending: &mut Option<Pending>, io: &impl Storage, stem: Option<&[u8]>) -> Option<Reload> {
    if !matches!(pending, Some(Pending::Rename { .. })) {
        return None;
    }
    let Pending::Rename {
        source,
        entry_start,
        extension_start,
    } = pending.take()?
    else {
        return None;
    };
    let stem = stem?;
    let old = source.bytes();
    let extension = &old[extension_start..];
    if stem.is_empty() || stem.len() >= LIMIT - extension.len() {
        return None;
    }
    let mut entry = Text::default();
    entry.assign_parts(&[stem, extension]).ok()?;
    let name = entry.bytes();
    if matches!(name, b"." | b"..")
        || name.iter().any(|c| matches!(c, b'/' | b'\\'))
        || name == composed(&old[entry_start..])?.bytes()
    {
        return None;
    }
    let target = join(split(old).0, name)?;
    if io.exists(target.bytes()) || !io.move_book(old, target.bytes()) {
        return None;
    }
    io.sleep_image_changed(target.bytes());
    Some(Reload::Renamed(entry))
}

pub enum Reload {
    Deleted,
    Renamed(Text),
}
