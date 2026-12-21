//! Host prototype of the operands that remain after a list activity exits.
use super::loans::{Detached, Loan};
use super::options::{Live, Saved};
use super::scene::{Command, Kind};
use super::Host;
use std::ffi::CStr;

#[derive(Clone, Copy)]
pub enum Label<'a> {
    Rom(&'static str),
    Local(&'a CStr),
}
#[derive(Clone, Copy)]
pub enum Shape {
    Text,
    Header(bool),
    Footer,
    Qr(u8),
    Bytes(u32),
    Prepared,
    PreparedBytes(u32),
    Custom,
    Icon { width: u16, scene_clip: bool },
}
pub struct Description<'a> {
    pub shape: Shape,
    pub labels: [Option<Label<'a>>; 4],
    pub binary: Option<&'a [u8]>,
}

#[derive(Clone, Copy)]
enum Field {
    Rom(&'static str),
    Offset(usize),
}
pub struct Leaf {
    pub shape: Shape,
    fields: [Option<Field>; 4],
    pub data: Vec<u8>,
    acquired: Option<u32>,
}

impl Leaf {
    fn copy(src: Description, host: &mut Host) -> Option<Self> {
        let mut leaf = Self {
            shape: src.shape,
            fields: [None; 4],
            data: Vec::new(),
            acquired: None,
        };
        if matches!(
            src.shape,
            Shape::Bytes(_) | Shape::PreparedBytes(_) | Shape::Qr(_)
        ) {
            let bytes = src.binary?;
            let len = bytes.len().checked_add(1)?;
            host.copy(len)?;
            leaf.data.try_reserve_exact(len).ok()?;
            leaf.data.extend_from_slice(bytes);
            leaf.data.push(0);
            return Some(leaf);
        }
        let mut size = 0usize;
        for (field, label) in leaf.fields.iter_mut().zip(src.labels) {
            *field = match label {
                None => None,
                Some(Label::Rom(s)) => Some(Field::Rom(s)),
                Some(Label::Local(s)) => {
                    let offset = size;
                    size = size.checked_add(s.to_bytes_with_nul().len())?;
                    Some(Field::Offset(offset))
                }
            };
        }
        if size != 0 {
            host.copy(size)?;
            leaf.data.try_reserve_exact(size).ok()?;
            for s in src.labels.into_iter().flatten() {
                if let Label::Local(s) = s {
                    leaf.data.extend_from_slice(s.to_bytes_with_nul());
                }
            }
        }
        Some(leaf)
    }
    pub fn label(&self, index: usize) -> Option<&str> {
        match self.fields[index]? {
            Field::Rom(s) => Some(s),
            Field::Offset(n) => CStr::from_bytes_until_nul(&self.data[n..])
                .ok()?
                .to_str()
                .ok(),
        }
    }
    pub fn ready(&self, command: &Command) -> bool {
        self.acquired == Some(command.resource)
    }
}

pub enum Popup<'a> {
    Empty,
    Message(&'static str, i16),
    Options(&'a Live<'a>, i16),
    Invalid,
}
enum Layer {
    Empty,
    Message(&'static str, i16),
    Dialog(Saved, i16),
}
pub enum Route {
    Current,
    Network,
    Suspended,
}
pub struct Input<'a> {
    pub source: &'a u8,
    pub displayed: &'a u8,
    pub route: Route,
    pub commands: Option<&'a [Command]>,
    pub used: usize,
    pub battery: u8,
    pub popups: [Popup<'a>; 2],
    pub reader: Option<(&'a Live<'a>, i16)>,
}
pub struct Sleep {
    commands: Vec<Command>,
    leaves: Vec<Leaf>,
    battery: u8,
    popups: [Layer; 2],
    reader: Option<(Saved, i16)>,
    orientation: i32,
    pixels: Option<Loan>,
    parent: Option<Loan>,
    repeat: bool,
}

fn resource(c: &Command) -> bool {
    matches!(
        Kind::from_byte(c.kind),
        Some(Kind::TextHandle | Kind::Bitmap | Kind::Page)
    )
}

impl Sleep {
    /// Safety: parent is a fresh, exclusive native handle. Its operation
    /// table and owner remain valid until the transferred loan drops.
    pub unsafe fn capture<'a>(
        src: Input<'_>,
        parent: *mut Detached,
        can_release: bool,
        host: &mut Host,
        describe: impl Fn(&Command) -> Option<Description<'a>>,
    ) -> Option<Self> {
        if !matches!(src.route, Route::Suspended) && !std::ptr::eq(src.source, src.displayed) {
            return None;
        }
        let original = src.commands?.get(..src.used)?;
        if original.is_empty() {
            return None;
        }
        host.allocate()?;
        let parent = Loan::take(parent);
        let orientation = host.angle;
        let reader = match src.reader {
            Some((widget, index)) => Some((
                Saved::capture(widget, |_| host.allocate().is_some())?,
                index,
            )),
            None => None,
        };
        let mut popups = [Layer::Empty, Layer::Empty];
        for (saved, popup) in popups.iter_mut().zip(src.popups) {
            *saved = match popup {
                Popup::Empty => Layer::Empty,
                Popup::Message(s, n) => Layer::Message(s, n),
                Popup::Options(widget, n) => {
                    Layer::Dialog(Saved::capture(widget, |_| host.allocate().is_some())?, n)
                }
                Popup::Invalid => return None,
            };
        }
        host.copy(original.len())?;
        let mut commands = Vec::new();
        commands.try_reserve_exact(original.len()).ok()?;
        commands.extend_from_slice(original);
        for c in &commands {
            if matches!(Kind::from_byte(c.kind)?, Kind::Text | Kind::HintText) {
                return None;
            }
        }
        let count = commands.iter().filter(|c| resource(c)).count();
        let mut leaves = Vec::new();
        if host.allocate().is_none() && count != 0 {
            return None;
        }
        leaves.try_reserve_exact(count).ok()?;
        for c in commands.iter_mut().filter(|c| resource(c)) {
            leaves.push(Leaf::copy(describe(c)?, host)?);
            c.resource = leaves.len().try_into().ok()?;
        }
        let mut list = Self {
            commands,
            leaves,
            orientation,
            battery: src.battery,
            popups,
            reader,
            pixels: None,
            repeat: parent.is_none() || can_release,
            parent,
        };
        if !matches!(src.route, Route::Network) {
            list.ensure_pixels(host)?;
        }
        Some(list)
    }

    pub fn prepare(slot: &mut Option<Self>, host: &mut Host) -> bool {
        let Some(list) = slot else { return false };
        if list.ensure_pixels(host).is_none() {
            *slot = None;
            return false;
        }
        true
    }

    fn ensure_pixels(&mut self, host: &mut Host) -> Option<()> {
        if self.pixels.is_some() {
            return Some(());
        }
        let old = host.angle;
        host.orient(self.orientation);
        let result = self.build(host);
        host.orient(old);
        self.pixels = Some(result?);
        Some(())
    }

    fn build(&mut self, host: &mut Host) -> Option<Loan> {
        host.frame()?;
        if self.parent.is_some() {
            if !Loan::prepare(&mut self.parent) {
                return None;
            }
            host.underlay();
        }
        let mut prepared = Prepared(&mut self.leaves);
        for c in self.commands.iter().filter(|c| resource(c)) {
            let leaf = prepared.get(c)?;
            if matches!(leaf.shape, Shape::Prepared | Shape::PreparedBytes(_)) {
                leaf.acquired = Some(host.acquire(c.resource)?);
            }
        }
        host.replay(self.parent.is_none(), self.battery);
        for c in &self.commands {
            host.command(c);
            if resource(c) {
                if c.generation != 1 {
                    return None;
                }
                host.freeze(c, prepared.get(c)?)?;
            }
        }
        for layer in &self.popups {
            match layer {
                Layer::Empty => (),
                Layer::Message(s, n) => host.message(s, *n),
                Layer::Dialog(saved, n) => host.dialog(saved, *n, false)?,
            }
        }
        if let Some((saved, n)) = &self.reader {
            host.dialog(saved, *n, true)?;
        }
        host.verify_and_deliver()
    }

    pub fn pixels(&mut self) -> Option<&mut Loan> {
        self.pixels.as_mut()
    }
    pub fn discard(&mut self) -> bool {
        if !self.repeat {
            return false;
        }
        self.pixels = None;
        if let Some(parent) = &mut self.parent {
            assert!(parent.release_pixels());
        }
        true
    }
}

// A failed acquisition must release every earlier owner in command order.
struct Prepared<'a>(&'a mut [Leaf]);
impl Prepared<'_> {
    fn get(&mut self, c: &Command) -> Option<&mut Leaf> {
        self.0.get_mut(c.resource.checked_sub(1)? as usize)
    }
}
impl Drop for Prepared<'_> {
    fn drop(&mut self) {
        for leaf in &mut *self.0 {
            if let Some(id) = leaf.acquired.take() {
                Host::release(id);
            }
        }
    }
}
