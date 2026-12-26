#![allow(unsafe_code)]
//! The visit borrows a single physical host. No callbacks into a second
//! catalog, and no references into the request or response survive a pass.
use super::super::super::alloc::vec::Vec;
#[cfg(test)]
use super::Hub;
use super::{Action, Catalog, Manifest, Plugins, State, Text, MORE};
#[cfg(feature = "app-test")]
use crate::catalog_list::{json, xml, CAPTURE_BUDGET};
#[cfg(feature = "app-test")]
use crate::catalog_policy::plugin::drain::catalog::*;
use crate::opds::Error;
#[cfg(not(feature = "app-test"))]
use crate::plugin::drain::catalog::*;
#[cfg(not(feature = "app-test"))]
use xp_core::catalog_list::{json, xml, CAPTURE_BUDGET};
use xp_ui::catalog::state::Window;

#[cfg(not(feature = "app-test"))]
mod device;
#[cfg(not(feature = "app-test"))]
mod screen;
#[cfg(not(feature = "app-test"))]
pub(in crate::app) use screen::create;
mod install;
#[cfg(all(feature = "plugin-credential-oracle", not(feature = "app-test")))]
mod oracle;
mod picker;
mod response;
#[cfg(test)]
mod tests;
mod view;

pub trait Reader {
    // The handle closes on drop, under the same HAL lock as each read.
    fn file_size(&self) -> Option<usize>;
    fn read(&mut self, buffer: &mut [u8]) -> isize;
}
pub trait Hal: Client + Disk {
    type File: Reader;
    fn open(&mut self, path: &[u8]) -> Option<Self::File>;
    #[cfg_attr(not(test), allow(dead_code))] // Only the host README read uses it.
    fn largest_block(&self) -> usize;
    fn session(&mut self, reuse: Option<bool>);
    fn remove(&mut self, path: &[u8]) -> bool;
    fn mkdir(&mut self, path: &[u8]) -> bool;
    fn directory(&mut self, path: &[u8]) -> bool;
    fn rmdir(&mut self, path: &[u8], recursive: bool) -> bool;
    // Replace each `<dest>.new` in order. Every path copy is reserved before
    // the first move: running out of memory notes it and moves nothing.
    // Err gives the index of the first file that was not moved.
    fn replace_all(&mut self, staged: &[Bytes]) -> Result<(), usize>;
    fn hide_prompt(&mut self);
    fn hidden(&self) -> bool;
    fn install_file(&mut self, request: &RequestBytes, dest: &[u8])
        -> Result<(), install::Failure>;
    fn sanitize(&self, name: &[u8]) -> Bytes;
    fn clear_book(&mut self, dest: &[u8]);
    // book.downloaded for the open catalog's plugin folder name.
    fn downloaded(&mut self, plugin: &[u8], dest: &[u8], title: &[u8]);
    // The event subscription table that delivery reads. It does not alias
    // the HAL's own state.
    fn table(&mut self) -> *mut Table;
    fn digest(&self, path: &[u8]) -> [u8; 32];
    // Clear the FilesIo::memory note.
    fn reset_memory(&mut self);
}

#[derive(Default)]
struct ItemRow {
    row: json::Row,
    directory: bool,
    status: Badge,
}
#[derive(Default, PartialEq, Debug)]
enum Badge {
    #[default]
    None,
    Available,
    Installed,
    Update,
}

struct Binding<'a, C> {
    io: C,
    vars: ContextVars<'a>,
    entries: Vec<Entry>,
    return_name: Bytes,
    // downloadFailure: the detail shown with a failed download.
    detail: Bytes,
    active: Option<usize>,
    doc: Option<Document>,
    rows: Vec<ItemRow>,
    more: bool,
}
impl<'a, C: Hal> Binding<'a, C> {
    fn new(io: C, identity: Identity<'a>) -> Self {
        Self {
            io,
            vars: ContextVars {
                identity,
                nav: Navigation::default(),
                credentials: Credentials::default(),
                memory: Default::default(),
            },
            entries: Vec::new(),
            return_name: Bytes::new(),
            detail: Bytes::new(),
            active: None,
            doc: None,
            rows: Vec::new(),
            more: false,
        }
    }

    /// An allocation failed since the last `take_memory`.
    fn out_of_memory(&self) -> bool {
        self.vars.memory.get() || self.io.out_of_memory()
    }
    /// Read and clear the allocation-failure note of the last steps.
    fn take_memory(&mut self) -> bool {
        let memory = self.out_of_memory();
        self.vars.memory.set(false);
        self.io.reset_memory();
        memory
    }
    /// The action to show: the memory error when a step ran out of memory,
    /// whatever result that step fell back to.
    fn settle(&mut self, action: Action) -> Action {
        if self.take_memory() {
            Action::Memory
        } else {
            action
        }
    }

    fn index(&mut self) -> Result<usize, i32> {
        self.doc.as_mut().ok_or(-1)?.index(&self.vars, &mut self.io)
    }

    fn fetch(&mut self, visit: &mut Plugins, state: &mut State) -> Result<(), Action> {
        let nav = &mut self.vars.nav;
        nav.page = state.page;
        nav.list = usize::try_from(state.current_list).ok();
        nav.query = join(&[visit.query.bytes()]).ok_or(Action::Memory)?;
        nav.xml_path = join(&[visit.xml_path.bytes()]).ok_or(Action::Memory)?;
        let result = visit.fetch(self);
        visit
            .xml_path
            .assign(&self.vars.nav.xml_path)
            .map_err(|_| Action::Memory)?;
        result?;
        if !self.reparse_response() {
            return Err(Action::Parse);
        }
        self.publish_more(state);
        Ok(())
    }

    fn publish_more(&self, state: &mut State) {
        state.plugin_flags = (state.plugin_flags & !MORE) | (u8::from(self.more) * MORE);
    }
}
impl<C: Hal> Catalog for Binding<'_, C> {
    fn remove_response(&mut self) {
        self.io.remove(RESPONSE);
    }
    fn discover(&mut self) -> (bool, bool) {
        self.entries = scan(&mut self.io);
        describe(&mut self.entries, &mut self.io);
        let installed = find(&mut self.io, b"pluginhub")
            .and_then(|dir| self.vars.join(&[&dir, b"/device.json"]))
            .is_some_and(|p| self.io.exists(&p));
        (installed, self.io.hidden())
    }
    fn refresh_subscriptions(&mut self) -> Option<usize> {
        let table = self.io.table();
        subscribe(&mut self.entries, &mut self.io, unsafe { &mut *table });
        self.active = None;
        self.doc = None;
        self.rows.clear();
        self.more = false;
        self.vars.nav = Navigation {
            page: 1,
            ..Default::default()
        };
        self.vars.credentials = Credentials::default();
        self.entries.iter().position(|e| e.name == self.return_name)
    }
    fn open_session(&mut self, reuse: bool) {
        self.io.session(Some(reuse))
    }
    fn release_session(&mut self) {
        self.io.session(None)
    }
    fn load_manifest(&mut self, index: usize) -> Option<Manifest> {
        let e = self.entries.get(index)?;
        if !e.device {
            return None;
        }
        // Back from a failed manifest load also restores this catalog.
        self.return_name = self.vars.join(&[&e.name])?;
        self.active = Some(index);
        let raw = self
            .io
            .read(&self.vars.join(&[&e.dir, b"/device.json"])?, 8192)?;
        let doc = Document::parse(&raw, &e.dir, &self.vars)?;
        let manifest = Manifest {
            lists: doc.lists.len(),
            dynamic: !doc.index.url.is_empty(),
            xml: doc.xml,
            device_code: doc.device_code,
        };
        self.doc = Some(doc);
        Some(manifest)
    }
    fn reparse_response(&mut self) -> bool {
        let Some(doc) = &self.doc else { return false };
        match response::parse(doc, &self.vars, &mut self.io, &mut self.rows) {
            Ok(more) => {
                self.more = more;
                true
            }
            Err(error) => {
                if error == Error::Allocation {
                    self.vars.memory.set(true)
                }
                false
            }
        }
    }
    fn item_count(&self) -> usize {
        self.rows.len()
    }
    fn item_id(&self, index: usize) -> &[u8] {
        &self.rows[index].row.fields[2]
    }
    fn picker_row(&self, index: usize) -> Option<(u32, bool)> {
        self.entries.get(index).map(|e| (e.kind, e.readme))
    }
    fn readme(&mut self, index: usize, limit: usize) -> Option<(&[u8], Text)> {
        let e = self.entries.get(index)?;
        if !e.readme {
            return None;
        }
        let mut file = self.io.open(&self.vars.join(&[&e.dir, b"/README.md"])?)?;
        // Match xp_hal_read_string. A directory has no readable file size.
        let size = file.file_size()?;
        if size == 0 || size > limit || self.io.largest_block() < size.checked_add(512)? {
            return None;
        }
        let mut complete = false;
        let text = Text::read(size, |out| complete = file.read(out) == size as isize).ok()?;
        complete.then_some((&e.title, text))
    }
    fn credentials(&mut self, previous: Option<i32>) -> Result<(), i32> {
        self.doc
            .as_ref()
            .ok_or(-1)?
            .authorize(&mut self.vars, &mut self.io, previous)
    }
    fn request_to_file(&mut self) -> i32 {
        self.doc
            .as_ref()
            .map_or(-1, |d| d.browse(&mut self.vars, &mut self.io))
    }
    fn hide_prompt_and_save(&mut self) {
        self.io.hide_prompt()
    }
    fn invalid(&self) -> bool {
        self.doc
            .as_ref()
            .is_some_and(|d| d.xml && d.item.is_empty())
    }
}

struct Notice {
    heading: Bytes,
    message: Bytes,
    confirm: Bytes,
    cancel: Bytes,
}
impl<C: Hal> Binding<'_, C> {
    fn marker_dir(&self, dir: &[u8]) -> Option<Bytes> {
        self.vars
            .join(&[b"/.crosspoint/notice_", &self.io.digest(dir)])
    }
    fn notice_marker(&self, id: &[u8]) -> Option<(Bytes, Bytes)> {
        if id.is_empty() {
            return None;
        }
        let dir = self.marker_dir(&self.entries.get(self.active?)?.dir)?;
        let path = self.vars.join(&[&dir, b"/", &self.io.digest(id), b".ok"])?;
        Some((dir, path))
    }
    fn notice(&mut self, index: usize) -> Result<Option<Notice>, Action> {
        let doc = self.doc.as_ref().ok_or(Action::Error)?;
        let l = doc.lists.get(index).ok_or(Action::Error)?;
        if l.message.is_empty()
            || self
                .notice_marker(&l.notice_id)
                .is_some_and(|(_, p)| self.io.exists(&p))
        {
            return Ok(None);
        }
        let vars = doc.variables(&self.vars, None);
        let expand = |v: &[u8]| {
            vars.expand(b"", v, false, usize::MAX, None)
                .ok_or(Action::Error)
        };
        Ok(Some(Notice {
            heading: expand(if l.heading.is_empty() {
                &l.title
            } else {
                &l.heading
            })?,
            message: expand(&l.message)?,
            confirm: expand(&l.confirm)?,
            cancel: expand(&l.cancel)?,
        }))
    }
    fn confirm(
        &mut self,
        visit: &Plugins,
        state: &mut State,
        index: usize,
        accepted: bool,
    ) -> Action {
        visit.notice(state, index, accepted, || {
            let Some((dir, path)) = self
                .doc
                .as_ref()
                .and_then(|d| d.lists.get(index))
                .and_then(|l| self.notice_marker(&l.notice_id))
            else {
                return true;
            };
            for p in [&b"/.crosspoint"[..], &dir] {
                if !self.io.exists(p) && !self.io.mkdir(p) {
                    return false;
                }
            }
            self.io.write(&path, b"1")
        })
    }
}

impl<C: Hal> Binding<'_, C> {
    fn begin_login(
        &mut self,
        state: &mut State,
        now: impl FnMut() -> u32,
    ) -> Result<Challenge, AuthFailure> {
        let doc = self.doc.as_ref().ok_or(AuthFailure::Authentication)?;
        let (challenge, first) = doc.begin(&self.vars, &mut self.io, now)?;
        state.auth_next_poll_ms = first;
        Ok(challenge)
    }

    fn poll_login(
        &mut self,
        visit: &mut Plugins,
        state: &mut State,
        challenge: &mut Challenge,
        now: impl FnMut() -> u32,
    ) -> Result<Action, AuthFailure> {
        let doc = self.doc.as_ref().ok_or(AuthFailure::Authentication)?;
        let outcome = doc.poll(
            &self.vars,
            challenge,
            &mut self.io,
            now,
            |next| state.auth_next_poll_ms = next,
            |io, value| doc.save(io, value),
        )?;
        Ok(match outcome {
            Outcome::Pending => Action::Stay,
            Outcome::StartBrowse => visit.start(state, self, Self::index),
        })
    }
}
