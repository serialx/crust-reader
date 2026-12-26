#![forbid(unsafe_code)]
//! Accents mode uses the root family, or the family with the most prose.
use super::{non_visible, start::fields, whitespace, Ancestor, Store, Vec};
use crate::{
    css,
    xml::{Event, Kind, Parser},
};

#[derive(Default, Clone, Copy)]
struct Frame {
    family: u32,
    paragraph: Option<u32>,
    alignment: u8,
    in_body: bool,
    ignored: bool,
}

pub struct Probe {
    parser: Parser,
    frames: Vec<Frame>,
    ancestors: Vec<Ancestor>,
    usage: Vec<(u32, usize)>,
    depth: usize,
    root: u32,
}

impl Probe {
    pub fn new() -> Option<Self> {
        let mut frames = Vec::new();
        let mut ancestors = Vec::new();
        let mut usage = Vec::new();
        frames.try_reserve_exact(16).ok()?;
        ancestors.try_reserve_exact(16).ok()?;
        usage.try_reserve_exact(33).ok()?;
        Some(Self {
            parser: Parser::new(),
            frames,
            ancestors,
            usage,
            depth: 0,
            root: 0,
        })
    }
    pub fn feed(&mut self, store: &Store, data: &[u8], end: bool) -> bool {
        if self.parser.feed(data, end) != data.len() {
            return false;
        }
        loop {
            let event = self.parser.next();
            let text = event
                .fields
                .first()
                .and_then(|f| event.data.get(f.range.clone()))
                .unwrap_or(&[]);
            match event.kind {
                Kind::Start => {
                    self.depth += 1;
                    if self.depth <= 16 {
                        let parent = self.frames.last().copied().unwrap_or_default();
                        let (frame, ancestor, root) =
                            start(store, &event, text, parent, &self.ancestors);
                        if let Some(family) = root {
                            self.root = family;
                        }
                        self.frames.push(frame);
                        self.ancestors.push(ancestor);
                    }
                }
                Kind::End => {
                    if self.depth <= 16 {
                        self.frames.pop();
                        self.ancestors.pop();
                    }
                    self.depth = self.depth.saturating_sub(1);
                }
                Kind::Text | Kind::Entity if self.depth <= 16 => {
                    let Some(frame) = self.frames.last() else {
                        continue;
                    };
                    if frame.ignored || !frame.in_body {
                        continue;
                    }
                    let Some(family) = frame.paragraph else {
                        continue;
                    };
                    let count = if matches!(event.kind, Kind::Entity) {
                        1
                    } else {
                        text.iter().filter(|&&b| !whitespace(b)).count()
                    };
                    if count != 0 {
                        if let Some(entry) = self.usage.iter_mut().find(|e| e.0 == family) {
                            entry.1 = entry.1.saturating_add(count);
                        } else if self.usage.len() < 33 {
                            self.usage.push((family, count));
                        }
                    }
                }
                Kind::Done | Kind::NeedInput => return true,
                Kind::Error => return false,
                _ => {}
            }
        }
    }
    pub fn family(&self) -> u32 {
        if self.root != 0 {
            return self.root;
        }
        self.usage
            .iter()
            .rev()
            .max_by_key(|e| e.1)
            .map_or(0, |e| e.0)
    }
}

fn start(
    store: &Store,
    event: &Event<'_>,
    name: &[u8],
    mut frame: Frame,
    ancestors: &[Ancestor],
) -> (Frame, Ancestor, Option<u32>) {
    let mut classes = b"".as_slice();
    let mut id = b"".as_slice();
    let mut inline = b"".as_slice();
    for (key, value) in fields(event) {
        match key {
            b"class" => classes = value,
            b"id" => id = value,
            b"style" => inline = value,
            b"hidden" => frame.ignored = true,
            _ => {}
        }
    }
    let mut style = store.resolve(name, classes, id, ancestors, false);
    if !inline.is_empty() {
        style.apply(&css::inline(inline));
    }
    let mut root = None;
    if style.flags() & (1 << 31) != 0 {
        frame.family = style.family();
        if matches!(name, b"html" | b"body") {
            root = Some(frame.family);
        }
    }
    if style.flags() & 1 != 0 {
        frame.alignment = style.0[0];
    }
    frame.in_body |= name == b"body";
    frame.ignored |= style.0[65] == 1
        || non_visible(name)
        || matches!(
            name,
            b"h1"
                | b"h2"
                | b"h3"
                | b"h4"
                | b"h5"
                | b"h6"
                | b"blockquote"
                | b"table"
                | b"nav"
                | b"aside"
                | b"figure"
                | b"pre"
                | b"rt"
        );
    if name == b"p" {
        frame.paragraph = Some(frame.family);
        frame.ignored |= matches!(frame.alignment, 2 | 3);
    }
    (frame, css::ancestor(name, classes, id), root)
}

#[test]
fn prose_dominates_accents_unless_root_specifies_family() {
    for root in [false, true] {
        let mut store = Store::default();
        let mut stream = css::Stream::default();
        stream.prepare().unwrap();
        stream.feed(
            &mut store,
            b"p{font-family:body}.note{font-family:note}.hidden{display:none}",
        );
        if root {
            stream.feed(&mut store, b"body{font-family:root}");
        }
        stream.finish(&mut store);
        let mut probe = Probe::new().unwrap();
        let html=br#"<html><body><p class="note">x</p><p>prose</p><aside><p class="note">ignore this</p></aside></body></html>"#;
        for part in html.chunks(3) {
            assert!(probe.feed(&store, part, false));
        }
        assert!(probe.feed(&store, b"", true));
        let family = if root {
            b"font-family:root"
        } else {
            b"font-family:body"
        };
        assert_eq!(probe.family(), css::inline(family).family());
    }
}
