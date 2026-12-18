use super::{file, hits, mem, storage, utf8, Facts, Rows, Session, State, Storage, Text, Vec};
use xp_ui::{
    home::{
        file_view::{self, Feedback, Layout},
        rows::{Resources, Row},
    },
    model::Effect,
    runtime::next_capacity,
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
pub trait Popup<R> {
    fn active(&self) -> bool;
    fn show(&mut self, headline: &[u8], options: &[Action]);
    fn current(&self, receipt: &R) -> bool;
    fn submit(
        &mut self,
        receipt: &R,
        rows: View<'_>,
        commands: &[Command],
        feedback: &Feedback,
    ) -> bool;
    fn plain(&mut self);
}

pub struct Completed<R> {
    receipt: R,
    snapshot: State,
    feedback: Feedback,
    count: usize,
}

impl<R> Session<R> {
    pub fn show_options(&mut self, popup: &mut impl Popup<R>) -> Option<()> {
        if self.state.picker != 0 || popup.active() || self.pending.is_some() {
            return None;
        }
        let entry = self.rows.get(self.state.list.selected as usize)?;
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
        popup.show(&headline[..n], &options[..if folder { 2 } else { 3 }]);
        Some(())
    }

    pub fn activate(&self) -> Effect {
        self.state.activate_bound(self.facts())
    }

    pub fn present_options(&self, popup: &mut impl Popup<R>) -> bool {
        if !popup.active() {
            return false;
        }
        if let Some(frame) = &self.completed {
            if popup.current(&frame.receipt)
                && popup.submit(
                    &frame.receipt,
                    self.view(),
                    &self.commands[..frame.count],
                    &frame.feedback,
                )
            {
                return true;
            }
        }
        popup.plain();
        true
    }

    fn view(&self) -> View<'_> {
        View {
            path: self.path(),
            names: Names::Live(&self.rows),
        }
    }

    pub fn render(
        &mut self,
        layout: Layout,
        metrics: &mut impl Metrics,
        present: impl FnOnce(View<'_>, &[Command], &Feedback) -> Option<R>,
    ) -> Result<(), Error> {
        let result = self.paint(layout, metrics, present);
        self.ready = result.is_ok();
        if self.ready {
            self.gate.publish(true);
        } else {
            self.state.list.last_repeat = 0;
            if metrics.wait_for_input() {
                self.gate.reject_until_input();
            } else {
                self.gate.reject();
            }
        }
        result
    }

    fn paint(
        &mut self,
        layout: Layout,
        metrics: &mut impl Metrics,
        present: impl FnOnce(View<'_>, &[Command], &Feedback) -> Option<R>,
    ) -> Result<(), Error> {
        let snapshot = self.state;
        let facts = self.facts();
        self.completed = None;
        let path = if self.directory.is_empty() {
            b"/"
        } else {
            self.directory.bytes()
        };
        let view = View {
            path,
            names: Names::Live(&self.rows),
        };
        let mut resources = Labels {
            view,
            metrics,
            prewarmed: &mut self.prewarmed,
        };
        let built = build(&mut self.commands, snapshot, facts, &layout, &mut resources)?;
        let receipt =
            present(view, &self.commands[..built.count], &built.feedback).ok_or(Error::Invalid)?;
        self.hits = built.hits;
        self.state
            .list
            .publish(&built.feedback.list, snapshot.list.pending_scroll);
        self.completed = Some(Completed {
            receipt,
            snapshot,
            feedback: built.feedback,
            count: built.count,
        });
        Ok(())
    }

    /// The host freezes any popup labels synchronously while the list is alive.
    pub fn exit(&mut self, current: impl FnOnce(&R) -> bool, handoff: impl FnOnce(Navigation<R>)) {
        if let Some(frame) = self.completed.take().filter(|f| current(&f.receipt)) {
            let window = Window::capture(&self.rows, &self.commands[..frame.count], frame.snapshot);
            handoff(Navigation {
                receipt: frame.receipt,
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

#[derive(Clone, Copy)]
enum Names<'a> {
    Live(&'a Rows),
    Saved(&'a Window),
}

#[derive(Clone, Copy)]
pub struct View<'a> {
    pub path: &'a [u8],
    names: Names<'a>,
}

impl<'a> View<'a> {
    pub fn get(self, index: usize) -> Option<&'a [u8]> {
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
    fn wait_for_input(&self) -> bool;
    // The path is the final label in the same glyph batch.
    fn prewarm(&mut self, view: View<'_>, first: usize, count: usize);
    fn extensions(&self) -> bool;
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
            .extension(i as usize, self.metrics.extensions())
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
        self.metrics.width(self.view, h, f, b)
    }
    fn height(&mut self, h: u32, f: i32, b: u8, n: u8, w: i16) -> Result<i32, Error> {
        self.metrics.height(self.view, h, f, b, n, w)
    }
    fn line(&mut self, f: i32) -> Result<i32, Error> {
        self.metrics.line(f)
    }
}

struct Built {
    count: usize,
    feedback: Feedback,
    hits: hits::Layout,
}

fn reserve(commands: &mut Vec<Command>, n: u16) -> Result<(), Error> {
    *commands = Vec::new();
    commands
        .try_reserve_exact(n as usize)
        .map_err(|_| Error::Capacity)?;
    commands.resize(n as usize, Command::default());
    Ok(())
}

fn build(
    commands: &mut Vec<Command>,
    state: State,
    facts: Facts,
    layout: &Layout,
    labels: &mut Labels<'_>,
) -> Result<Built, Error> {
    if commands.is_empty() {
        reserve(commands, 32)?;
    }
    'grow: loop {
        let mut snapshot = state;
        for pass in 0..=8 {
            let mut hits = hits::Layout::default();
            let mut arena = Arena::with_hit_sink(commands, &mut hits)?;
            let feedback = match file_view::view(
                &mut arena,
                &snapshot,
                facts,
                layout,
                labels.view.path,
                labels,
            ) {
                Err(Error::Capacity) => {
                    let n = commands.len() as u16;
                    let small = next_capacity(n, 0, 4, 128).ok_or(Error::Capacity)?;
                    if reserve(
                        commands,
                        next_capacity(n, 0, 16, 128).ok_or(Error::Capacity)?,
                    )
                    .is_err()
                    {
                        reserve(commands, small)?;
                    }
                    continue 'grow;
                }
                other => other?,
            };
            let count = arena.finish(Refresh::Fast, 1)?.commands.len();
            if feedback.list.follow == 0 || pass == 8 {
                return Ok(Built {
                    count,
                    feedback,
                    hits,
                });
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
        // Include the partially visible final label, which has no hit rectangle.
        let mut first = rows.len();
        let mut end = 0;
        for command in commands {
            let h = command.resource;
            if command.kind == Kind::TextHandle as u8 && h < file_view::PATH_SUFFIX && h % 4 == 1 {
                first = first.min(h as usize / 4);
                end = end.max(h as usize / 4 + 1);
            }
        }
        if end <= first || end > rows.len() || end - first > WINDOW {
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

pub struct Navigation<R> {
    pub receipt: R,
    directory: Text,
    state: State,
    count: usize,
    window: Option<Window>,
}
impl<R> Navigation<R> {
    pub fn finish_loading(&mut self) {
        self.window = None;
    }

    pub fn replay(
        &mut self,
        io: &impl Storage,
        mut layout: Layout,
        metrics: &mut impl Metrics,
        mut freeze: impl FnMut(&R, View<'_>, &[Command], &Feedback) -> bool,
    ) -> bool {
        let path = if self.directory.is_empty() {
            b"/"
        } else {
            self.directory.bytes()
        };
        loop {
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
                scanned = Rows::scan(io, path, state.picker != 0, &mut buffer).unwrap_or_default();
                _scratch = buffer;
                let folder = scanned
                    .get(state.list.selected as usize)
                    .is_some_and(|s| s.ends_with(b"/"));
                (Names::Live(&scanned), scanned.len(), folder)
            };
            let view = View { path, names };
            let facts = file::Facts {
                count: count as u16,
                root: (path == b"/").into(),
                directory: folder.into(),
                ..Facts::default()
            };
            let mut commands = Vec::new();
            let _ = reserve(&mut commands, self.count as u16);
            let mut labels = Labels {
                view,
                metrics,
                prewarmed: &mut None,
            };
            if let Ok(built) = build(&mut commands, state, facts, &layout, &mut labels) {
                if built.count == self.count
                    && freeze(
                        &self.receipt,
                        view,
                        &commands[..built.count],
                        &built.feedback,
                    )
                {
                    return true;
                }
            }
            if self.window.take().is_none() {
                return false;
            }
        }
    }
}
