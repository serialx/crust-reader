// SAFETY(unsafe_code): The HAL and library string slots stay at their original addresses until destruction.
use super::{
    bytes, native,
    protocol::{self, Fields, Input, Output, Path, Request},
    Span,
};
use xp_core::sync::mapping::Rich;

// Keep the same library string primitive on every board, including its small
// buffer, exact growth on assign versus construction, and refusal semantics.
// All populated fields live in the fixed manual owner or the sleep task slot.
// Only empty strings can be moved. Adoption switches the selected row.
use core::mem::MaybeUninit;
#[repr(C)]
pub(in crate::app) struct Text {
    slot: [MaybeUninit<usize>; 6],
    live: bool,
}
unsafe extern "C" {
    fn xp_exchange_text_init(slot: &mut Text, value: Span, assign: bool, inner: usize, outer: bool);
    safe fn xp_exchange_text_view(slot: &Text) -> Span;
    safe fn xp_exchange_text_drop(slot: &mut Text);
}
impl Default for Text {
    fn default() -> Self {
        Self {
            slot: [MaybeUninit::uninit(); 6],
            live: false,
        }
    }
}
impl Drop for Text {
    fn drop(&mut self) {
        if self.live {
            xp_exchange_text_drop(self)
        }
    }
}
impl Text {
    pub(in crate::app) fn copy(&mut self, src: &[u8], assign: bool) {
        self.fill(Span::new(src), assign, 0, false)
    }
    fn fill(&mut self, src: Span, assign: bool, inner: usize, outer: bool) {
        if self.live {
            xp_exchange_text_drop(self)
        }
        // SAFETY: all inputs are borrowed from the request or its decoder
        // during this synchronous copy. The native primitive uses placement new.
        unsafe { xp_exchange_text_init(self, src, assign, inner, outer) }
        self.live = true;
    }
    pub(in crate::app) fn bytes(&self) -> &[u8] {
        // SAFETY: a field cannot be replaced while its bytes are borrowed.
        unsafe { bytes(self.span()) }
    }
    fn span(&self) -> Span {
        if self.live {
            xp_exchange_text_view(self)
        } else {
            Span::new(&[])
        }
    }
    fn path(&mut self, p: &Path) {
        self.fill(p.text, false, p.inner, p.outer)
    }
}
pub(in crate::app) fn rich(r: &Rich) -> Rich {
    Rich {
        pct: r.pct,
        spine: r.spine,
        page: r.page,
        pages: r.pages,
        paragraph: r.paragraph,
        has_paragraph: r.has_paragraph,
    }
}
#[derive(Default)]
pub(in crate::app) struct Pull {
    pub(in crate::app) xpath: Text,
    device_id: Text,
    pub(in crate::app) device: Text,
    pub(in crate::app) progress: Text,
    document: Text,
    pub(in crate::app) percentage: f32,
    pub(in crate::app) position: Option<Rich>,
}
impl protocol::Receive for Pull {
    fn receive(&mut self, o: &Output) {
        self.document.fill(o.document, false, 0, false);
        self.progress.path(&o.progress);
        self.percentage = o.percentage;
        self.device.fill(o.device, false, 0, false);
        self.device_id.fill(o.device_id, false, 0, false);
        self.position = o.has_position.then(|| rich(&o.rich));
        if o.has_position {
            self.xpath.path(&o.xpath)
        }
    }
}
impl Pull {
    // Keep destruction and initialization of a full row out of the callers.
    #[inline(never)]
    pub(in crate::app) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(in crate::app) fn fetch(&mut self, document: &[u8]) -> u32 {
        protocol::execute(Request::Get(document, self))
    }
}
#[derive(Default)]
pub(in crate::app) struct Local {
    xpath: Text,
    series: Text,
    asin: Text,
    isbn: Text,
    extra: Text,
    authors: Text,
    title: Text,
    filename: Text,
    progress: Text,
    document: Text,
    position: Option<Rich>,
    percentage: f32,
    metadata: bool,
    index: Option<f32>,
}
impl Local {
    pub(in crate::app) fn document(&mut self, document: &[u8]) {
        self.document.copy(document, true)
    }
    pub(in crate::app) fn write(
        &mut self,
        path: &[u8],
        pct: f32,
        position: Option<&Rich>,
        sleep: bool,
    ) {
        self.progress.copy(path, sleep);
        self.percentage = pct;
        self.position = position.map(rich);
        if position.is_some() {
            self.xpath.copy(self.progress.bytes(), true)
        }
    }
    pub(in crate::app) fn metadata(&mut self, fields: [&[u8]; 3], sleep: bool) {
        self.metadata = true;
        self.filename.copy(fields[0], sleep);
        self.title.copy(fields[1], sleep);
        self.authors.copy(fields[2], sleep);
    }
    pub(in crate::app) fn extended(&mut self, fields: [&[u8]; 3], index: Option<f32>, sleep: bool) {
        self.isbn.copy(fields[0], sleep);
        self.asin.copy(fields[1], sleep);
        self.series.copy(fields[2], sleep);
        self.index = index;
    }
    // The manual owner and staged sleep slot never move between this call and drop.
    pub(in crate::app) fn sidecar(&mut self, path: &[u8], sleep: bool) {
        if let Some(file) = super::sidecar_path(path) {
            native::sidecar(&mut self.extra, &file, sleep);
            self.extra.live = true;
        }
    }
    pub(super) fn percentage(&self) -> f32 {
        self.percentage
    }
    #[inline(never)]
    pub(in crate::app) fn send(&self) -> u32 {
        let input = Input {
            document: self.document.span(),
            progress: self.progress.span(),
            xpath: self.xpath.span(),
            percentage: self.percentage,
            has_position: self.position.is_some(),
            has_metadata: self.metadata,
            rich: self.position.as_ref().map(rich).unwrap_or(Rich {
                pct: 0,
                spine: 0,
                page: 0,
                pages: 0,
                paragraph: 0,
                has_paragraph: 0,
            }),
            metadata: Fields {
                filename: self.filename.span(),
                title: self.title.span(),
                authors: self.authors.span(),
                extra: self.extra.span(),
                isbn: self.isbn.span(),
                asin: self.asin.span(),
                series: self.series.span(),
                index: self.index.unwrap_or_default(),
                has_index: self.index.is_some(),
            },
        };
        protocol::execute(Request::Put(&input))
    }
}
