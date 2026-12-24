//! One publication per render-locked visit. The resource guard protects the
//! command arena and its backing rows. Only snapshot/commit take the model
//! lock. Neither the renderer nor a resource destructor runs in that lock.
use super::alloc::vec::Vec;
use xp_ui::{
    runtime::{next_capacity, Publication, SceneGate},
    scene::{Command, Error},
};

// The chapter lists take their titles from here when their painters move to Rust.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::app) mod chapter_cuts;
mod cuts;
pub use cuts::Cuts;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Key<R> {
    pub source: R,
    generation: u64,
}

/// The model stores hits under this same key. The sole command allocation
/// stays with the resource owner. Signature covers the used span including
/// cuts and source data, labels covers the resolved renderer inputs.
#[derive(Clone, Copy)]
pub struct Receipt<R, S, F> {
    pub key: Key<R>,
    pub snapshot: S,
    pub feedback: F,
    pub count: usize,
    pub signature: u64,
    pub labels: u64,
}

pub struct Model<S, H, R> {
    pub state: S,
    pub gate: SceneGate,
    generation: u64,
    // The key alone makes hits visible. Assigning the layout in place avoids
    // staging another complete hit map on the render stack during publish.
    publication: Option<Key<R>>,
    hits: H,
    closed: bool,
}

impl<S, H, R: Copy + Eq> Model<S, H, R> {
    pub fn new(state: S) -> Self
    where
        H: Default,
    {
        Self {
            state,
            gate: SceneGate::default(),
            generation: 0,
            publication: None,
            hits: H::default(),
            closed: false,
        }
    }
    pub fn hits(&self) -> Option<&H> {
        self.publication.map(|_| &self.hits)
    }
    pub fn current(&self, key: Key<R>) -> bool {
        self.publication == Some(key)
    }
    pub fn changed(&mut self) {
        self.publication = None;
        self.generation = self.generation.wrapping_add(1);
    }
    pub fn close(&mut self) {
        self.changed();
        self.closed = true;
    }
}

pub trait Lock<S, H, R> {
    fn with<T>(&mut self, f: impl FnOnce(&mut Model<S, H, R>) -> T) -> T;
}
impl<S, H, R> Lock<S, H, R> for Model<S, H, R> {
    fn with<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        f(self)
    }
}

#[derive(Clone, Copy)]
pub struct Snapshot<S, R> {
    pub state: S,
    pub previous: Option<Key<R>>,
    generation: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Rejected(Error),
    Stale,
    Closed,
}

/// A source is a non-recycled renderer slot identity. Forget before replacing
/// commands. The owner serializes replacement with the render token. Prepare
/// installs the new source but does not transfer it.
pub trait Surface<R> {
    fn source(&self) -> Option<R>;
    fn forget(&mut self, source: R);
    fn uses_bands(&self) -> bool;
    fn wait_for_input(&self) -> bool;
    fn requeue(&mut self);
    fn transfer(&mut self);
}

impl<S, R> Snapshot<S, R> {
    pub fn key(&self, source: R) -> Key<R> {
        Key {
            source,
            generation: self.generation,
        }
    }
}

pub struct Prepared<R, H, F> {
    pub source: R,
    pub hits: H,
    pub feedback: F,
}

/// Move the resource guard into prepare. Its loan ends before publication and
/// transfer. A retired visit cannot be revived by an in-flight render.
/// Screen policy owns the gate transition. It can veto publication for
/// screen-specific state changes even when the resource generation matches.
pub fn present<'a, S: Copy, H: Copy + 'a, R: Copy + Eq, F: Copy, T: Surface<R>>(
    model: &mut impl Lock<S, H, R>,
    surface: &mut T,
    prepare: impl FnOnce(Snapshot<S, R>, &mut T) -> Result<Prepared<R, &'a H, F>, Error>,
    publish: impl FnOnce(&mut S, &mut SceneGate, &S, &F) -> Publication,
    reject: impl FnOnce(&mut S, &mut SceneGate, bool),
) -> Result<(Key<R>, F), Failure> {
    present_with_snapshot(model, surface, |state| *state, prepare, publish, reject)
}

/// A large snapshot may live in the screen's render-owned staging area.
/// Capture under the same lock as the publication key and pass its loan
/// through the normal stale, rejection and transfer checks.
pub fn present_with_snapshot<'a, S, Q: Copy, H: Copy + 'a, R: Copy + Eq, F: Copy, T: Surface<R>>(
    model: &mut impl Lock<S, H, R>,
    surface: &mut T,
    capture: impl FnOnce(&S) -> Q,
    prepare: impl FnOnce(Snapshot<Q, R>, &mut T) -> Result<Prepared<R, &'a H, F>, Error>,
    publish: impl FnOnce(&mut S, &mut SceneGate, &Q, &F) -> Publication,
    reject: impl FnOnce(&mut S, &mut SceneGate, bool),
) -> Result<(Key<R>, F), Failure> {
    let snapshot = model.with(|m| {
        if m.closed {
            return Err(Failure::Closed);
        }
        m.generation = m.generation.wrapping_add(1);
        Ok(Snapshot {
            state: capture(&m.state),
            previous: m.publication.take(),
            generation: m.generation,
        })
    })?;
    let result = prepare(snapshot, surface);
    let live = surface.source();
    let wait = surface.wait_for_input();
    let installed = result.as_ref().ok().map(|p| p.source);
    let outcome = model.with(|m| {
        if m.closed {
            return Err(Failure::Closed);
        }
        if snapshot.generation != m.generation || (installed.is_some() && installed != live) {
            return Err(Failure::Stale);
        }
        let p = result.map_err(|e| {
            reject(&mut m.state, &mut m.gate, wait);
            Failure::Rejected(e)
        })?;
        let key = snapshot.key(p.source);
        if publish(&mut m.state, &mut m.gate, &snapshot.state, &p.feedback) == Publication::Stale {
            return Err(Failure::Stale);
        }
        m.hits = *p.hits;
        m.publication = Some(key);
        Ok((key, p.feedback))
    });
    if outcome.is_ok() {
        surface.transfer();
    } else {
        if let Some(source) = installed.filter(|s| Some(*s) == live) {
            surface.forget(source)
        }
        if matches!(outcome, Err(Failure::Stale)) {
            surface.requeue()
        }
    }
    outcome
}

/// ReaderChromeCommands retains the last requested capacity on allocation
/// failure. A smaller retry explicitly resets it before requesting +4.
#[derive(Default)]
pub struct Commands {
    buffer: Vec<Command>,
    requested: u16,
}
impl core::ops::Deref for Commands {
    type Target = [Command];
    fn deref(&self) -> &Self::Target {
        &self.buffer
    }
}
impl core::ops::DerefMut for Commands {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.buffer
    }
}
impl Commands {
    pub fn reserve(&mut self, n: u16) -> Result<(), Error> {
        if n > 128 || n == 0 {
            return Err(Error::Capacity);
        }
        if self.len() >= usize::from(n) {
            return Ok(());
        }
        self.requested = n.max(self.requested);
        self.buffer = Vec::new();
        self.buffer
            .try_reserve_exact(self.requested.into())
            .map_err(|_| Error::Capacity)?;
        self.buffer
            .resize(self.requested.into(), Command::default());
        Ok(())
    }
    pub fn grow(&mut self, small_retry: bool) -> Result<(), Error> {
        let n = self.requested;
        let next = next_capacity(n, 0, 16, 128).ok_or(Error::Capacity)?;
        if self.reserve(next).is_err() {
            if !small_retry {
                return Err(Error::Capacity);
            }
            self.requested = 0;
            self.reserve(next_capacity(n, 0, 4, 128).ok_or(Error::Capacity)?)?;
        }
        Ok(())
    }
}

/// Hash only initialized values. The command ABI is repr(C), 32 bytes
/// (8+4+4+4+2+2+8), with no padding. Include the saved cut fields.
pub fn signature(commands: &[Command]) -> u64 {
    const _: () = assert!(core::mem::size_of::<Command>() == 32);
    let bytes = unsafe {
        core::slice::from_raw_parts(
            commands.as_ptr().cast::<u8>(),
            core::mem::size_of_val(commands),
        )
    };
    extend(0xcbf29ce484222325, bytes)
}
pub fn extend(mut hash: u64, bytes: &[u8]) -> u64 {
    for byte in bytes.len().to_le_bytes().iter().chain(bytes) {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
    }
    hash
}

/// A detached underlay owns just the used command span and the labels
/// resolved in command order. No view, font pointer or framebuffer escapes.
#[cfg(test)]
pub struct Frozen<R> {
    pub key: Key<R>,
    commands: Vec<Command>,
    labels: Vec<u8>,
}
#[cfg(test)]
impl<R: Copy + Eq> Frozen<R> {
    pub fn capture(
        key: Key<R>,
        commands: &[Command],
        labels: impl Fn(&mut dyn FnMut(&[u8])) -> Option<()>,
    ) -> Option<Self> {
        let mut size = 0usize;
        labels(&mut |s| size = size.saturating_add(s.len()).saturating_add(1))?;
        let mut copy = Vec::new();
        copy.try_reserve_exact(commands.len()).ok()?;
        copy.extend_from_slice(commands);
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size).ok()?;
        let mut valid = true;
        labels(&mut |s| {
            if s.len() >= size - bytes.len() || s.contains(&0) {
                valid = false;
                return;
            }
            bytes.extend_from_slice(s);
            bytes.push(0);
        })?;
        (valid && bytes.len() == size).then_some(Self {
            key,
            commands: copy,
            labels: bytes,
        })
    }
    /// Dialog text is already a terminated arena. Save the exact visible
    /// labels, including wrapped headline slices and the selected styling.
    pub fn popup(key: Key<R>, scene: &xp_ui::scene::Scene<'_>) -> Option<Self> {
        scene.validate(|_, _| false).ok()?;
        let mut commands = Vec::new();
        commands.try_reserve_exact(scene.commands.len()).ok()?;
        commands.extend_from_slice(scene.commands);
        let mut labels = Vec::new();
        labels.try_reserve_exact(scene.text.len()).ok()?;
        labels.extend_from_slice(scene.text);
        Some(Self {
            key,
            commands,
            labels,
        })
    }
    pub fn replay(&self, current: Key<R>, paint: impl FnOnce(&[Command], &[u8]) -> bool) -> bool {
        self.key == current && paint(&self.commands, &self.labels)
    }
}
