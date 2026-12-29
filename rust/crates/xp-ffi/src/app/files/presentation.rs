#![forbid(unsafe_code)]
use super::{file, hits, mem, storage, utf8, Facts, Rows, Session, State, Storage, Text, Vec};
#[cfg(test)]
use crate::app::row_presenter::Frozen;
use crate::app::row_presenter::{
    self as presenter, Commands, Cuts, Failure, Key, Prepared, Surface,
};
use xp_ui::{
    home::{
        file_view::{self, Feedback, Layout},
        rows::{Resources, Row},
    },
    model::Effect,
    scene::{Arena, Command, Error, Kind, Refresh},
};

const WINDOW: usize = 24;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    Delete,
    Rename,
}

/// Synchronous loan. A popup may use only the exact source that supplied its rows.
#[cfg(test)]
pub trait Popup<R> {
    fn prewarm(&mut self);
    fn active(&self) -> bool;
    fn show(&mut self, headline: &[u8], options: &[Action]);
    fn current(&self, receipt: &R) -> bool;
    /// Stage the overlay synchronously. No panel writes until transfer.
    fn submit(&mut self, key: Key<R>, loan: Loan<'_>) -> bool;
    fn transfer(&mut self);
    fn plain(&mut self) -> bool;
}

#[derive(Clone, Copy)]
pub struct Loan<'a> {
    pub view: View<'a>,
    pub commands: &'a [Command],
    pub feedback: &'a Feedback,
}

pub trait Target<R>: Surface<R> {
    /// A native recorder can consume the command encoding instead of
    /// borrowing the presenter scratch through the language boundary.
    fn encode_before_loan(&self) -> bool {
        false
    }
    fn band(&mut self, loan: Loan<'_>, cuts: &mut Cuts) -> Option<R>;
    fn buffered(&mut self, loan: Loan<'_>) -> Option<R>;
}

/// Localized, mapped labels and stable icon identifiers are renderer inputs.
pub trait Chrome {
    fn icons(&self) -> bool;
    fn extensions(&self) -> bool;
    fn label(&self, handle: u32) -> Option<&[u8]>;
    fn footer(&self, home: bool, rows: bool, select: bool) -> [&[u8]; 4];
    fn icon(&self, name: &[u8]) -> Option<&[u8]>;
}
impl<'a> Loan<'a> {
    pub(super) fn checked<R>(
        path: &'a [u8],
        rows: &'a Rows,
        commands: &'a [Command],
        frame: &'a Completed<R>,
    ) -> Option<Self> {
        let commands = commands.get(..frame.count)?;
        let view = View::live(path, rows).visible(commands)?;
        if view.signature(commands) != Some(frame.signature) {
            return None;
        }
        Some(Self {
            view,
            commands,
            feedback: &frame.feedback,
        })
    }
    pub(super) fn label_signature(&self, chrome: &dyn Chrome) -> Option<u64> {
        let mut hash = 0;
        self.labels(chrome, &mut |label| hash = presenter::extend(hash, label))?;
        Some(hash)
    }

    pub fn labels(&self, chrome: &dyn Chrome, emit: &mut dyn FnMut(&[u8])) -> Option<()> {
        use file_view::*;
        let v = self.view;
        let f = self.feedback;
        let mut buf = [0; 512];
        for c in self.commands {
            let h = c.resource;
            match h {
                HEADER_FOLDER => emit(v.path.rsplit(|&b| b == b'/').next()?),
                FOOTER => {
                    for s in chrome.footer(f.back_home != 0, f.has_rows != 0, f.select_file != 0) {
                        emit(s)
                    }
                }
                PATH => emit(v.path_text(f, (&mut buf[..256]).try_into().ok()?)?),
                HEADER_ROOT | HEADER_PICKER | EMPTY | NO_BIN => emit(chrome.label(h)?),
                1..PATH_SUFFIX if c.kind == Kind::TextHandle as u8 => {
                    let i = (h as usize - 1) / 4;
                    match h % 4 {
                        1 => {
                            let n = v.label(i, chrome.icons(), &mut buf)?;
                            emit(&buf[..n])
                        }
                        2 => emit(v.extension(i, chrome.extensions())?),
                        _ => return None,
                    }
                }
                1..PATH_SUFFIX if c.kind == Kind::Bitmap as u8 => {
                    emit(chrome.icon(v.get((h as usize - 1) / 4)?)?)
                }
                _ if c.kind == Kind::Bitmap as u8 => emit(chrome.label(h)?),
                _ => {}
            }
        }
        Some(())
    }
}

pub type Completed<R> = presenter::Receipt<R, State, Feedback>;

#[derive(Default)]
pub(super) struct Stage {
    hits: hits::Layout,
    cuts: Cuts,
}

/// All fields here are borrowed under one resource guard. Nothing refers
/// to model storage, so input can advance while the renderer has this loan.
pub struct Frame<'a, R> {
    view: View<'a>,
    commands: &'a mut Commands,
    prewarmed: &'a mut Option<usize>,
    completed: &'a mut Option<Completed<R>>,
}

impl<R: Copy + Eq> Session<R> {
    #[cfg(test)]
    pub fn show_options(&mut self, popup: &mut impl Popup<R>) -> Option<()> {
        if popup.active() {
            return None;
        }
        self.show_using(|headline, actions| popup.show(headline, actions))
    }
    pub(super) fn show_using(&mut self, show: impl FnOnce(&[u8], &[Action])) -> Option<()> {
        if self.model.state.picker != 0 || self.pending.is_some() {
            return None;
        }
        let entry = self.rows.get(self.model.state.list.selected as usize)?;
        let folder = entry.ends_with(b"/");
        let name = entry.strip_suffix(b"/").unwrap_or(entry);
        let headline = self.scratch.as_deref_mut()?;
        if name.len() >= headline.len() {
            return None;
        }
        headline[..name.len()].copy_from_slice(name);
        let n = utf8::compose_in_place(&mut headline[..name.len()]);
        headline[n] = 0;
        let options = [Action::Open, Action::Delete, Action::Rename];
        show(&headline[..n], &options[..if folder { 2 } else { 3 }]);
        Some(())
    }

    pub fn activate(&self) -> Effect {
        self.model.state.activate_bound(self.facts())
    }

    fn loan(&self, current: impl FnOnce(&R) -> bool) -> Option<Loan<'_>> {
        let frame = self.completed.as_ref()?;
        if !self.model.current(frame.key) || !current(&frame.key.source) {
            return None;
        }
        Loan::checked(self.path(), &self.rows, &self.commands, frame)
    }

    #[cfg(test)]
    pub fn present_options(
        &self,
        popup: &mut impl Popup<R>,
        chrome: &dyn Chrome,
    ) -> Result<bool, Failure> {
        if !popup.active() {
            return Ok(false);
        }
        if let Some(frame) = &self.completed {
            if let Some(loan) = self.loan(|r| popup.current(r)) {
                popup.prewarm();
                if loan.label_signature(chrome) == Some(frame.labels)
                    && popup.current(&frame.key.source)
                    && popup.submit(frame.key, loan)
                    && popup.current(&frame.key.source)
                {
                    popup.transfer();
                    return Ok(true);
                }
            }
        }
        popup
            .plain()
            .then_some(true)
            .ok_or(Failure::Rejected(Error::Invalid))
    }

    #[cfg(test)]
    pub fn freeze(&self, current: impl Fn(&R) -> bool, chrome: &dyn Chrome) -> Option<Frozen<R>> {
        let loan = self.loan(&current)?;
        let frame = self.completed.as_ref()?;
        Frozen::capture(frame.key, loan.commands, |emit| {
            let mut hash = 0;
            loan.labels(chrome, &mut |s| {
                hash = presenter::extend(hash, s);
                emit(s)
            })?;
            (hash == frame.labels && current(&frame.key.source)).then_some(())
        })
    }

    #[cfg(test)]
    pub fn render_frame(
        &mut self,
        layout: Layout,
        metrics: &mut impl Metrics,
        target: &mut impl Target<R>,
        popup: &mut impl Popup<R>,
    ) -> Result<(), Failure> {
        if self.present_options(popup, metrics.chrome())? {
            return Ok(());
        }
        self.paint(layout, metrics, target)
    }

    #[cfg(test)]
    pub fn paint(
        &mut self,
        layout: Layout,
        metrics: &mut impl Metrics,
        target: &mut impl Target<R>,
    ) -> Result<(), Failure> {
        let (model, frame) = self.frame();
        frame.paint(model, layout, metrics, target, &mut Stage::default())
    }

    #[cfg(test)]
    pub fn frame(&mut self) -> (&mut super::Model<State, hits::Layout, R>, Frame<'_, R>) {
        let frame = Frame::new(
            &self.directory,
            &self.rows,
            &mut self.commands,
            &mut self.prewarmed,
            &mut self.completed,
        );
        (&mut self.model, frame)
    }

    /// The host freezes any popup labels synchronously while the list is alive.
    pub fn exit(&mut self, current: impl FnOnce(&R) -> bool, handoff: impl FnOnce(Navigation<R>)) {
        let signature = self
            .loan(current)
            .and_then(|loan| loan.view.kept_signature(loan.commands));
        self.model.close();
        if let Some((frame, signature)) = self.completed.take().zip(signature) {
            let window = Window::capture(&self.rows, &self.commands[..frame.count], frame.snapshot);
            handoff(Navigation {
                key: frame.key,
                signature,
                labels: frame.labels,
                directory: mem::take(&mut self.directory),
                state: frame.snapshot,
                count: frame.count,
                window,
            });
        }
        self.rows = Rows::default();
        self.scratch = None;
    }
}

impl<'a, R: Copy + Eq> Frame<'a, R> {
    pub(super) fn new(
        directory: &'a Text,
        rows: &'a Rows,
        commands: &'a mut Commands,
        prewarmed: &'a mut Option<usize>,
        completed: &'a mut Option<Completed<R>>,
    ) -> Self {
        let path = if directory.is_empty() {
            b"/"
        } else {
            directory.bytes()
        };
        Self {
            view: View::live(path, rows),
            commands,
            prewarmed,
            completed,
        }
    }
    pub(super) fn paint(
        self,
        model: &mut impl presenter::Lock<State, hits::Layout, R>,
        layout: Layout,
        metrics: &mut impl Metrics,
        target: &mut impl Target<R>,
        stage: &mut Stage,
    ) -> Result<(), Failure> {
        let view = self.view;
        let Stage {
            hits: staging,
            cuts,
        } = stage;
        presenter::present(
            model,
            target,
            move |snapshot, target| {
                let old = self
                    .completed
                    .as_ref()
                    .filter(|f| target.source() == Some(f.key.source));
                let valid = old.filter(|f| Some(f.key) == snapshot.previous);
                let saved = valid.and_then(|f| {
                    self.commands
                        .get(..f.count)
                        .filter(|cmds| view.signature(cmds) == Some(f.signature))
                });
                cuts.reset(metrics.generation(), saved.unwrap_or_default());
                if let Some(frame) = old {
                    target.forget(frame.key.source)
                }
                *self.completed = None;
                let state = snapshot.state;
                let facts = Facts {
                    count: view.end as u16,
                    root: u8::from(view.path == b"/"),
                    directory: u8::from(
                        view.get(state.list.selected as usize)
                            .is_some_and(|s| s.ends_with(b"/")),
                    ),
                    ..Facts::default()
                };
                let mut labels = Labels {
                    view,
                    metrics,
                    prewarmed: self.prewarmed,
                    cuts,
                };
                let built = build(self.commands, state, facts, &layout, &mut labels, staging)?;
                let commands = &mut self.commands[..built.count];
                let visible = view.visible(commands).ok_or(Error::Invalid)?;
                // The synchronous physical recorder decodes the same cut
                // fields that are used for replay. Never lend mutable commands.
                if target.encode_before_loan() {
                    cuts.save(commands, metrics.generation());
                }
                let loan = Loan {
                    view: visible,
                    commands,
                    feedback: &built.feedback,
                };
                let label_hash = loan
                    .label_signature(metrics.chrome())
                    .ok_or(Error::Invalid)?;
                let bands = target.uses_bands();
                let source = if let Some(id) = bands.then(|| target.band(loan, cuts)).flatten() {
                    if !target.encode_before_loan() {
                        cuts.save(commands, metrics.generation());
                    }
                    id
                } else {
                    if bands && target.wait_for_input() {
                        return Err(Error::Invalid);
                    }
                    target.buffered(loan).ok_or(Error::Invalid)?
                };
                let signature = visible.signature(commands).ok_or(Error::Invalid)?;
                // Stage under the resource guard. Only Model::current makes
                // this receipt observable as a published frame.
                *self.completed = Some(Completed {
                    key: snapshot.key(source),
                    snapshot: state,
                    feedback: built.feedback,
                    count: built.count,
                    signature,
                    labels: label_hash,
                });
                Ok(Prepared {
                    source,
                    hits: &*staging,
                    feedback: built.feedback,
                })
            },
            |state, gate, snapshot, feedback| {
                state
                    .list
                    .publish(&feedback.list, snapshot.list.pending_scroll);
                gate.publish(true)
            },
            |s, gate, wait| {
                if wait {
                    gate.reject_until_input()
                } else {
                    gate.reject()
                }
                s.list.last_repeat = 0;
            },
        )?;
        Ok(())
    }
}
#[derive(Clone, Copy)]
enum Names<'a> {
    Live(&'a Rows),
    Saved(&'a Window),
}

#[derive(Clone, Copy)]
pub struct View<'a> {
    pub path: &'a [u8],
    names: Names<'a>,
    first: usize,
    end: usize,
}

impl<'a> View<'a> {
    pub(super) fn live(path: &'a [u8], rows: &'a Rows) -> Self {
        Self {
            path,
            names: Names::Live(rows),
            first: 0,
            end: rows.len(),
        }
    }
    fn visible(mut self, commands: &[Command]) -> Option<Self> {
        let mut first = usize::MAX;
        let mut end = 0;
        for c in commands {
            let h = c.resource;
            if c.kind == Kind::TextHandle as u8 && h < file_view::PATH_SUFFIX && h % 4 == 1 {
                first = first.min(h as usize / 4);
                end = end.max(h as usize / 4 + 1);
            }
        }
        first = first.min(end);
        if end - first > WINDOW || first < self.first || end > self.end {
            return None;
        }
        self.first = first;
        self.end = end;
        Some(self)
    }
    fn signature(self, commands: &[Command]) -> Option<u64> {
        self.signed(commands, presenter::signature(commands))
    }
    /// A kept list is rebuilt after the fonts may have loaded again, so its receipt has no cuts.
    fn kept_signature(self, commands: &[Command]) -> Option<u64> {
        self.signed(commands, Cuts::signature(commands))
    }
    fn signed(self, commands: &[Command], hash: u64) -> Option<u64> {
        let mut hash = presenter::extend(hash, self.path);
        let visible = self.visible(commands)?;
        for i in visible.first..visible.end {
            hash = presenter::extend(hash, visible.get(i)?)
        }
        Some(hash)
    }
    pub fn path_text(self, f: &Feedback, buf: &'a mut [u8; 256]) -> Option<&'a [u8]> {
        if f.path_truncated == 0 {
            return Some(self.path);
        }
        let suffix = self.path.get(f.path_start as usize..)?;
        let n = suffix.len().min(252);
        buf[..3].copy_from_slice("…".as_bytes());
        buf[3..3 + n].copy_from_slice(&suffix[..n]);
        buf[3 + n] = 0;
        Some(&buf[..3 + n])
    }
    pub fn get(self, index: usize) -> Option<&'a [u8]> {
        if !(self.first..self.end).contains(&index) {
            return None;
        }
        match self.names {
            Names::Live(rows) => rows.get(index),
            Names::Saved(window) => {
                let &(start, len) = window.entries.get(index.checked_sub(window.first)?)?;
                window
                    .names
                    .get(start as usize..start as usize + len as usize)
            }
        }
    }

    pub fn label(self, index: usize, icons: bool, out: &mut [u8; 512]) -> Option<usize> {
        let entry = self.get(index)?;
        let folder = entry.strip_suffix(b"/");
        let name = folder.unwrap_or_else(|| &entry[..dot(entry)]);
        let bracket = usize::from(folder.is_some() && !icons);
        out[bracket..][..name.len()].copy_from_slice(name);
        if bracket != 0 {
            out[0] = b'[';
            out[name.len() + 1] = b']';
        }
        let n = utf8::compose_in_place(&mut out[..name.len() + 2 * bracket]);
        out[n] = 0;
        Some(n)
    }

    pub fn extension(self, index: usize, show: bool) -> Option<&'a [u8]> {
        let name = self.get(index)?;
        let dot = dot(name);
        if name.ends_with(b"/") || (!show && name[..dot].iter().any(|&b| b != b' ')) {
            return Some(b"");
        }
        Some(&name[dot..name.len().min(dot + 15)])
    }
}

fn dot(name: &[u8]) -> usize {
    name.iter().rposition(|&c| c == b'.').unwrap_or(name.len())
}

pub trait Metrics {
    fn generation(&self) -> Option<u32> {
        None
    }
    fn split(
        &mut self,
        _view: View<'_>,
        _h: u32,
        _font: i32,
        _style: u8,
        _width: i16,
    ) -> Option<(u16, u16)> {
        None
    }
    // The path is the final label in the same glyph batch.
    fn prewarm(&mut self, view: View<'_>, first: usize, count: usize);
    fn chrome(&self) -> &dyn Chrome;
    fn icon_width(&self, name: &[u8]) -> i16;
    fn width(&mut self, view: View<'_>, handle: u32, font: i32, bold: u8) -> Result<i32, Error>;
    fn height(
        &mut self,
        view: View<'_>,
        handle: u32,
        font: i32,
        bold: u8,
        lines: u8,
        width: i16,
    ) -> Result<i32, Error>;
    fn line(&mut self, font: i32) -> Result<i32, Error>;
}

struct Labels<'a> {
    view: View<'a>,
    metrics: &'a mut dyn Metrics,
    prewarmed: &'a mut Option<usize>,
    cuts: &'a mut Cuts,
}
impl Resources for Labels<'_> {
    fn window(&mut self, first: u16, _: u16) -> Result<(), Error> {
        let (start, count) = match self.view.names {
            Names::Live(rows) => (
                (first as usize).min(rows.len().saturating_sub(WINDOW)),
                WINDOW.min(rows.len()),
            ),
            Names::Saved(w) => (w.first, w.entries.len()),
        };
        self.view.first = start;
        self.view.end = start + count;
        if *self.prewarmed != Some(start) {
            *self.prewarmed = Some(start);
            self.metrics.prewarm(self.view, start, count);
        }
        Ok(())
    }
    fn row(&mut self, i: u16) -> Result<Row, Error> {
        let h = 4 * u32::from(i) + 1;
        let icon_size = self
            .metrics
            .icon_width(self.view.get(i as usize).ok_or(Error::Invalid)?);
        if !(0..=128).contains(&icon_size) {
            return Err(Error::Invalid);
        }
        let ext = self
            .view
            .extension(i as usize, self.metrics.chrome().extensions())
            .ok_or(Error::Invalid)?;
        Ok(Row {
            label: h,
            icon_size,
            icon: if icon_size > 0 { h + 3 } else { 0 },
            value: if ext.is_empty() { 0 } else { h + 1 },
            ..Row::default()
        })
    }
    fn width(&mut self, h: u32, f: i32, b: u8) -> Result<i32, Error> {
        let view = if h >= file_view::PATH_SUFFIX {
            View {
                first: 0,
                end: 0,
                ..self.view
            }
        } else {
            self.view
        };
        let width = self.metrics.width(view, h, f, b)?;
        (0..=32767)
            .contains(&width)
            .then_some(width)
            .ok_or(Error::Invalid)
    }
    fn height(&mut self, h: u32, f: i32, b: u8, n: u8, w: i16) -> Result<i32, Error> {
        let generation = if n == 2
            && !self
                .view
                .get(h as usize / 4)
                .ok_or(Error::Invalid)?
                .ends_with(b"/")
        {
            self.metrics.generation()
        } else {
            None
        };
        self.cuts.measure(h, (f, b), w, generation, || {
            let height = self.metrics.height(self.view, h, f, b, n, w)?;
            if !(0..=32767).contains(&height) {
                return Err(Error::Invalid);
            }
            let split =
                if generation.is_some() && Some(height) == self.metrics.line(f)?.checked_mul(2) {
                    self.metrics.split(self.view, h, f, b, w)
                } else {
                    None
                };
            Ok((height, split))
        })
    }
    fn line(&mut self, f: i32) -> Result<i32, Error> {
        let line = self.metrics.line(f)?;
        (1..=8192)
            .contains(&line)
            .then_some(line)
            .ok_or(Error::Invalid)
    }
}

struct Built {
    count: usize,
    feedback: Feedback,
}

fn build(
    commands: &mut Commands,
    state: State,
    facts: Facts,
    layout: &Layout,
    labels: &mut Labels<'_>,
    hits: &mut hits::Layout,
) -> Result<Built, Error> {
    if commands.is_empty() {
        commands.reserve(32)?;
    }
    'grow: loop {
        let mut snapshot = state;
        for pass in 0..=8 {
            *hits = hits::Layout::default();
            let mut arena = Arena::with_hit_sink(commands, hits)?;
            let feedback = match file_view::view(
                &mut arena,
                &snapshot,
                facts,
                layout,
                labels.view.path,
                labels,
            ) {
                Err(Error::Capacity) => {
                    commands.grow(true)?;
                    continue 'grow;
                }
                other => other?,
            };
            let count = arena.finish(Refresh::Fast, 1)?.commands.len();
            if feedback.list.follow == 0 || pass == 8 {
                return Ok(Built { count, feedback });
            }
            snapshot.list = feedback.list;
        }
    }
}

struct Window {
    names: Vec<u8>,
    entries: Vec<(u16, u16)>,
    first: usize,
    count: usize,
    selected_folder: bool,
}

impl Window {
    fn capture(rows: &Rows, commands: &[Command], state: State) -> Option<Self> {
        // A partially visible last row has a label even without a hit.
        let View { first, end, .. } = View::live(b"", rows).visible(commands)?;
        if end == first {
            return None;
        }
        let mut bytes = 0;
        for i in first..end {
            bytes += rows.get(i)?.len() + 1;
        }
        // C3 NavigationRows has five words plus a padded flag. Preserve its cutoff.
        if 24 + 4 * (end - first) + bytes > 4096 - 64 {
            return None;
        }
        let mut entries = Vec::new();
        let mut names = Vec::new();
        let index = entries.try_reserve_exact(end - first);
        names.try_reserve_exact(bytes).ok()?;
        index.ok()?;
        for i in first..end {
            let name = rows.get(i)?;
            entries.push((names.len() as u16, name.len() as u16));
            names.extend_from_slice(name);
            names.push(0);
        }
        let selected_folder = rows
            .get(state.list.selected as usize)
            .is_some_and(|s| s.ends_with(b"/"));
        Some(Self {
            names,
            entries,
            first,
            count: rows.len(),
            selected_folder,
        })
    }
}

/// Lay out a kept list. Its scratch leaves the stack before the caller paints the rows.
#[inline(never)]
fn rebuild(
    commands: &mut Commands,
    state: &State,
    facts: Facts,
    layout: &Layout,
    view: View<'_>,
    metrics: &mut dyn Metrics,
) -> Result<Built, Error> {
    let mut cuts = Cuts::read(metrics.generation(), &[]);
    let mut labels = Labels {
        cuts: &mut cuts,
        view,
        metrics,
        prewarmed: &mut None,
    };
    let built = build(
        commands,
        *state,
        facts,
        layout,
        &mut labels,
        &mut hits::Layout::default(),
    )?;
    cuts.save(&mut commands[..built.count], metrics.generation());
    Ok(built)
}

pub struct Navigation<R> {
    pub key: Key<R>,
    signature: u64,
    labels: u64,
    directory: Text,
    state: State,
    count: usize,
    window: Option<Window>,
}
impl<R: Copy> Navigation<R> {
    pub fn finish_loading(&mut self) {
        self.window = None;
    }

    pub fn replay(
        &mut self,
        io: &impl Storage,
        // Lent, because a copy would lie below the whole recording.
        layout: &mut Layout,
        metrics: &mut impl Metrics,
        current: impl Fn(Key<R>) -> bool,
        mut freeze: impl FnMut(&R, View<'_>, &[Command], &Feedback) -> bool,
    ) -> bool {
        let path = if self.directory.is_empty() {
            b"/"
        } else {
            self.directory.bytes()
        };
        loop {
            if !current(self.key) {
                return false;
            }
            let mut state = self.state;
            let scanned;
            let _scratch;
            let (names, count, folder) = if let Some(w) = &self.window {
                layout.replay_rows = w.entries.len() as u8;
                state.list.top = w.first as i32;
                state.list.follow = 0;
                state.list.pending_scroll = 0;
                (Names::Saved(w), w.count, w.selected_folder)
            } else {
                layout.replay_rows = 0;
                let Some(mut buffer) = storage::scratch() else {
                    return false;
                };
                scanned = Rows::scan(
                    io,
                    self.directory.folder_name(),
                    state.picker != 0,
                    &mut buffer,
                )
                .unwrap_or_default();
                _scratch = buffer;
                let folder = scanned
                    .get(state.list.selected as usize)
                    .is_some_and(|s| s.ends_with(b"/"));
                (Names::Live(&scanned), scanned.len(), folder)
            };
            let view = View {
                path,
                names,
                first: 0,
                end: count,
            };
            let facts = file::Facts {
                count: count as u16,
                root: (path == b"/").into(),
                directory: folder.into(),
                ..Facts::default()
            };
            let mut commands = Commands::default();
            if commands.reserve(self.count as u16).is_err() {
                commands = Commands::default();
            }
            if let Ok(built) = rebuild(&mut commands, &state, facts, layout, view, metrics) {
                let commands = &commands[..built.count];
                if let Some(visible) = view.visible(commands) {
                    let loan = Loan {
                        view: visible,
                        commands,
                        feedback: &built.feedback,
                    };
                    if built.count == self.count
                        && visible.kept_signature(commands) == Some(self.signature)
                        && loan.label_signature(metrics.chrome()) == Some(self.labels)
                        && current(self.key)
                        && freeze(&self.key.source, visible, commands, &built.feedback)
                    {
                        return current(self.key);
                    }
                }
            }
            if self.window.take().is_none() {
                return false;
            }
        }
    }
}
