//! The visit borrows a single physical host. No callbacks into a second
//! catalog, and no references into the request or response survive a pass.
use super::{Action, Catalog, Hub, Manifest, Plugins, State, Text, MORE};
use crate::catalog_list::{json, xml, CAPTURE_BUDGET};
use crate::catalog_policy::plugin::drain::catalog::*;
use crate::opds::Error;
use xp_ui::catalog::state::Window;

mod install;
mod picker;
mod response;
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
    fn largest_block(&self) -> usize;
    fn session(&mut self, reuse: Option<bool>);
    fn remove(&mut self, path: &[u8]) -> bool;
    fn mkdir(&mut self, path: &[u8]) -> bool;
    fn directory(&mut self, path: &[u8]) -> bool;
    fn rmdir(&mut self, path: &[u8], recursive: bool) -> bool;
    fn replace(&mut self, staged: &[u8], dest: &[u8]) -> bool;
    fn hide_prompt(&mut self);
    fn hidden(&self) -> bool;
    fn install_file(&mut self, request: &RequestBytes, dest: &[u8])
        -> Result<(), install::Failure>;
    fn sanitize(&self, name: &[u8]) -> Bytes;
    fn clear_book(&mut self, dest: &[u8]);
    fn downloaded(&mut self, dest: &[u8], title: &[u8]);
    fn digest(&self, path: &[u8]) -> [u8; 32];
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
    table: Table,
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
            },
            entries: Vec::new(),
            return_name: Bytes::new(),
            table: empty_table(),
            active: None,
            doc: None,
            rows: Vec::new(),
            more: false,
        }
    }

    fn index(&mut self) -> Result<usize, i32> {
        self.doc.as_mut().ok_or(-1)?.index(&self.vars, &mut self.io)
    }

    fn fetch(&mut self, visit: &mut Plugins, state: &mut State) -> Result<(), Action> {
        let nav = &mut self.vars.nav;
        nav.page = state.page;
        nav.list = usize::try_from(state.current_list).ok();
        nav.query = join(&[visit.query.bytes()]).ok_or(Action::Error)?;
        nav.xml_path = join(&[visit.xml_path.bytes()]).ok_or(Action::Error)?;
        let result = visit.fetch(self);
        visit
            .xml_path
            .assign(&self.vars.nav.xml_path)
            .map_err(|_| Action::Error)?;
        result?;
        if !self.reparse_response() {
            return Err(Action::Error);
        }
        self.publish_more(state);
        Ok(())
    }

    fn publish_more(&self, state: &mut State) {
        state.plugin_flags = (state.plugin_flags & !MORE) | u8::from(self.more) * MORE;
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
            .and_then(|dir| join(&[&dir, b"/device.json"]))
            .is_some_and(|p| self.io.exists(&p));
        (installed, self.io.hidden())
    }
    fn refresh_subscriptions(&mut self) -> Option<usize> {
        subscribe(&mut self.entries, &mut self.io, &mut self.table);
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
        self.return_name = join(&[&e.name])?;
        self.active = Some(index);
        let raw = self.io.read(&join(&[&e.dir, b"/device.json"])?, 8192)?;
        let doc = Document::parse(&raw, &e.dir, &self.vars.identity)?;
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
            Err(_) => false,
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
        let mut file = self.io.open(&join(&[&e.dir, b"/README.md"])?)?;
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
}

struct Notice {
    heading: Bytes,
    message: Bytes,
    confirm: Bytes,
    cancel: Bytes,
}
impl<C: Hal> Binding<'_, C> {
    fn marker_dir(&self, dir: &[u8]) -> Option<Bytes> {
        join(&[b"/.crosspoint/notice_", &self.io.digest(dir)])
    }
    fn notice_marker(&self, id: &[u8]) -> Option<(Bytes, Bytes)> {
        if id.is_empty() {
            return None;
        }
        let dir = self.marker_dir(&self.entries.get(self.active?)?.dir)?;
        let path = join(&[&dir, b"/", &self.io.digest(id), b".ok"])?;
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
