extern crate alloc;

use super::abi;
use alloc::{collections::TryReserveError, vec::Vec};
use core::ffi::c_void;
#[cfg(not(crust_shipping))]
use core::ptr::NonNull;

/// Owned text has one trailing NUL so native painting borrows without allocating.
#[derive(Default)]
pub struct Text {
    bytes: Vec<u8>,
}

impl AsRef<[u8]> for Text {
    fn as_ref(&self) -> &[u8] {
        self.bytes()
    }
}

impl Text {
    /// Fill initialized text bytes without exposing the trailing NUL to the reader.
    pub fn read(length: usize, fill: impl FnOnce(&mut [u8])) -> Result<Self, TryReserveError> {
        let mut text = Self::default();
        if length == 0 {
            fill(&mut []);
        } else {
            text.bytes.try_reserve_exact(length.saturating_add(1))?;
            text.bytes.resize(length + 1, 0);
            fill(&mut text.bytes[..length]);
        }
        Ok(text)
    }

    pub fn copy(bytes: &[u8]) -> Result<Self, TryReserveError> {
        let mut text = Self::default();
        text.assign(bytes)?;
        Ok(text)
    }

    pub fn assign(&mut self, bytes: &[u8]) -> Result<(), TryReserveError> {
        self.assign_parts(&[bytes])
    }

    pub fn assign_parts(&mut self, parts: &[&[u8]]) -> Result<(), TryReserveError> {
        let length = parts
            .iter()
            .fold(0usize, |total, part| total.saturating_add(part.len()));
        if length == 0 {
            self.bytes.clear();
            return Ok(());
        }
        let needed = length.saturating_add(1);
        self.bytes
            .try_reserve_exact(needed.saturating_sub(self.bytes.len()))?;
        self.bytes.clear();
        for part in parts {
            self.bytes.extend_from_slice(part);
        }
        self.bytes.push(0);
        Ok(())
    }

    pub fn append(&mut self, bytes: &[u8]) -> Result<(), TryReserveError> {
        if bytes.is_empty() {
            return Ok(());
        }
        let length = self.bytes.len().saturating_sub(1);
        let needed = length.saturating_add(bytes.len()).saturating_add(1);
        self.bytes
            .try_reserve_exact(needed.saturating_sub(self.bytes.len()))?;
        self.bytes.truncate(length);
        self.bytes.extend_from_slice(bytes);
        self.bytes.push(0);
        Ok(())
    }

    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    pub(crate) fn allocated_bytes(&self) -> usize {
        self.bytes.capacity()
    }

    /// The Library reader fills this exact extent and keeps the trailing NUL.
    pub(super) fn resize_terminated(&mut self, n: usize) -> Option<*mut u8> {
        let size = n.checked_add(1)?;
        self.bytes
            .try_reserve_exact(size.saturating_sub(self.bytes.len()))
            .ok()?;
        self.bytes.resize(size, 0);
        self.bytes[n] = 0;
        Some(self.bytes.as_mut_ptr())
    }
    /// The native card sees the prefix up to the first NUL, even when
    /// the logical text contains more bytes. An empty Text has no backing NUL.
    pub(super) fn card_name(&self) -> &core::ffi::CStr {
        if self.bytes.is_empty() {
            c""
        } else {
            core::ffi::CStr::from_bytes_until_nul(&self.bytes).expect("Text always ends in NUL")
        }
    }

    pub(super) fn folder_name(&self) -> &core::ffi::CStr {
        if self.is_empty() {
            c"/"
        } else {
            self.card_name()
        }
    }

    pub fn bytes(&self) -> &[u8] {
        self.bytes
            .get(..self.bytes.len().saturating_sub(1))
            .unwrap_or(&[])
    }

    /// Reuse terminated row storage without allocating a separate indentation string.
    pub fn assign_indented(&mut self, spaces: usize, text: &[u8]) -> Result<(), TryReserveError> {
        if spaces == 0 && text.is_empty() {
            self.bytes.clear();
            return Ok(());
        }
        let needed = spaces.saturating_add(text.len()).saturating_add(1);
        self.bytes
            .try_reserve_exact(needed.saturating_sub(self.bytes.len()))?;
        self.bytes.clear();
        self.bytes.resize(spaces, b' ');
        self.bytes.extend_from_slice(text);
        self.bytes.push(0);
        Ok(())
    }

    pub(crate) fn label(&self) -> Label<'_> {
        if self.bytes.is_empty() {
            Label::new(b"\0")
        } else {
            Label::new(&self.bytes)
        }
    }

    pub fn wire(&self) -> abi::Text {
        self.label().wire()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes().is_empty()
    }

    pub fn clear(&mut self) {
        self.bytes.clear();
    }

    pub fn receive(call: impl FnOnce(abi::TextSink, *mut c_void) -> u8) -> Option<Self> {
        struct Capture(Option<Text>);
        unsafe extern "C" fn sink(context: *mut c_void, text: abi::Text) -> u8 {
            let capture = unsafe { &mut *context.cast::<Capture>() };
            let Some(bytes) = (unsafe { text.bytes() }) else {
                return 0;
            };
            let Ok(owned) = Text::copy(bytes) else {
                return 0;
            };
            capture.0 = Some(owned);
            1
        }
        let mut capture = Capture(None);
        if call(sink, (&mut capture as *mut Capture).cast()) == 0 {
            return None;
        }
        capture.0
    }
}

pub struct Identity {
    pub path: Text,
    pub title: Text,
    pub author: Text,
}

pub struct Recent {
    pub identity: Identity,
    pub cover: Text,
}

impl Recent {
    pub unsafe fn copy(book: &abi::Book) -> Option<Self> {
        Some(Self {
            identity: Identity {
                path: Text::copy(unsafe { book.path.bytes() }?).ok()?,
                title: Text::copy(unsafe { book.title.bytes() }?).ok()?,
                author: Text::copy(unsafe { book.author.bytes() }?).ok()?,
            },
            cover: Text::copy(unsafe { book.cover.bytes() }?).ok()?,
        })
    }
}

pub struct Buffer {
    #[cfg(crust_shipping)]
    memory: crust_platform::Buffer,
    #[cfg(not(crust_shipping))]
    data: NonNull<u8>,
    #[cfg(not(crust_shipping))]
    len: usize,
    #[cfg(not(crust_shipping))]
    domain: abi::MemoryDomain,
    services: &'static abi::Resources,
}

impl Buffer {
    /// Takes ownership of a buffer allocated by these services in this domain.
    ///
    /// # Safety
    /// `data` must be null or a live, uniquely owned allocation of at least `len`
    /// bytes, released by `services.buffer_release` with the same domain.
    pub(crate) unsafe fn from_raw(
        services: &'static abi::Resources,
        domain: abi::MemoryDomain,
        data: *mut u8,
        len: usize,
    ) -> Option<Self> {
        #[cfg(crust_shipping)]
        return Some(Self {
            memory: crust_platform::Buffer::from_raw(data, len, domain)?,
            services,
        });
        #[cfg(not(crust_shipping))]
        Some(Self {
            data: NonNull::new(data)?,
            len,
            domain,
            services,
        })
    }

    pub(crate) fn as_ptr(&self) -> *mut u8 {
        #[cfg(crust_shipping)]
        return self.memory.as_ptr();
        #[cfg(not(crust_shipping))]
        self.data.as_ptr()
    }

    pub fn allocate(
        services: &'static abi::Resources,
        domain: abi::MemoryDomain,
        len: usize,
    ) -> Option<Self> {
        #[cfg(crust_shipping)]
        return Some(Self {
            memory: crust_platform::Buffer::allocate(domain, len)?,
            services,
        });
        #[cfg(not(crust_shipping))]
        {
            if len == 0 {
                return None;
            }
            let data = NonNull::new(unsafe { (services.buffer_allocate)(domain, len) })?;
            Some(Self {
                data,
                len,
                domain,
                services,
            })
        }
    }
    pub fn len(&self) -> usize {
        #[cfg(crust_shipping)]
        return self.memory.byte_len();
        #[cfg(not(crust_shipping))]
        self.len
    }

    fn span(&self, offset: usize, bytes: usize) -> Option<*mut u8> {
        if bytes == 0 || offset.checked_add(bytes)? > self.len() {
            return None;
        }
        Some(unsafe { self.as_ptr().add(offset) })
    }

    pub fn read(&mut self, rect: xp_ui::scene::Rect, offset: usize, bytes: usize) -> bool {
        self.span(offset, bytes)
            .is_some_and(|data| unsafe { (self.services.region_read)(rect, data, bytes) != 0 })
    }

    pub fn write(&self, rect: xp_ui::scene::Rect, offset: usize, bytes: usize) -> bool {
        self.span(offset, bytes)
            .is_some_and(|data| unsafe { (self.services.region_write)(rect, data, bytes) != 0 })
    }
}

#[cfg(not(crust_shipping))]
impl Drop for Buffer {
    fn drop(&mut self) {
        unsafe { (self.services.buffer_release)(self.domain, self.data.as_ptr()) };
    }
}

impl abi::Resources {
    /// Nonempty labels include a trailing NUL outside their published length.
    pub unsafe fn draw_footer(&self, labels: &[abi::TerminatedText; 4]) {
        #[cfg(any(test, feature = "app-test"))]
        (self.footer_draw)(labels.as_ptr());
        #[cfg(not(any(test, feature = "app-test")))]
        {
            // TerminatedText is transparent over Text. Keep the four labels borrowed.
            let text = &*core::ptr::from_ref(labels).cast::<[abi::Text; 4]>();
            super::hints::paint(self, text, None);
        }
    }

    /// The command and terminated resource are lent under the render lock for this call.
    pub unsafe fn draw_text(
        &self,
        command: *const xp_ui::scene::Command,
        clip: xp_ui::scene::Rect,
        text: abi::Text,
    ) {
        #[cfg(any(test, feature = "app-test"))]
        (self.text_draw)(command, clip, text);
        #[cfg(not(any(test, feature = "app-test")))]
        super::text_paint::paint(&*command, clip, text);
    }

    /// # Safety
    /// The renderer, input and font owners must be live for this synchronous snapshot.
    /// Keep the scratch facts out of the shared child entry and render frames.
    #[inline(never)]
    pub unsafe fn sample_utility(&self, layout: &mut xp_ui::utility::Layout) -> bool {
        let mut facts = core::mem::MaybeUninit::<xp_ui::utility::Facts>::uninit();
        let facts = unsafe {
            (self.theme_snapshot)(core::ptr::null_mut(), facts.as_mut_ptr());
            facts.assume_init_ref()
        };
        *layout = facts.compose(unsafe { self.line_height(facts.metrics.body_font) });
        #[cfg(not(any(test, feature = "app-test")))]
        {
            layout.screen_orientation = super::frontlight::xp_panel_orientation();
        }
        facts.edge_buttons != 0
    }

    pub unsafe fn translate(&self, id: u16) -> abi::Text {
        self.translate_terminated(id).text()
    }
    #[cfg(not(any(test, feature = "app-test")))]
    pub(super) unsafe fn text_provider(&self) -> xp_core::textm::native::Provider {
        crate::font_registry::xp_font_registry_provider(self.font_owner.get().cast())
    }
    pub unsafe fn text_width(&self, text: abi::Text, font: i32, style: u8) -> i32 {
        #[cfg(any(test, feature = "app-test"))]
        {
            (self.text_width)(text, font, style)
        }
        #[cfg(not(any(test, feature = "app-test")))]
        {
            let provider = self.text_provider();
            let bytes = text.bytes().unwrap_or_default();
            let len = bytes
                .iter()
                .position(|&byte| byte == 0)
                .unwrap_or(bytes.len());
            crate::textm::xp_native_width(&provider, font, text.data, len, style, -1)
        }
    }
    pub unsafe fn line_height(&self, font: i32) -> i32 {
        #[cfg(any(test, feature = "app-test"))]
        {
            (self.line_height)(font)
        }
        #[cfg(not(any(test, feature = "app-test")))]
        {
            let owner = self.font_owner.get().cast();
            let data = crate::font_registry::Owner::data(owner, font, 0);
            if data.is_null() {
                crate::font_registry::report(
                    owner,
                    xp_core::textm::native::DiagnosticEvent::MissingFont as u32,
                    font as u32,
                );
                return 0;
            }
            i32::from((*data).advance_y)
        }
    }
}

/// A terminated byte span tied to the translation table or the owner's buffer.
/// The wire value alone cannot express this lifetime.
#[derive(Clone, Copy)]
pub(crate) struct Label<'a> {
    wire: abi::Text,
    loan: core::marker::PhantomData<&'a [u8]>,
}

impl<'a> Label<'a> {
    pub(crate) fn from_cstr(text: &'a core::ffi::CStr) -> Self {
        Self::new(text.to_bytes_with_nul())
    }

    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self {
            wire: abi::Text::from_terminated(bytes),
            loan: core::marker::PhantomData,
        }
    }

    pub(crate) fn wire(self) -> abi::Text {
        self.wire
    }

    pub(crate) fn bytes(self) -> &'a [u8] {
        // SAFETY: only new and label construct spans. Both retain the source
        // through 'a. The trailing NUL is outside the published length.
        unsafe { self.wire.bytes() }.unwrap_or_default()
    }
}

impl abi::Resources {
    pub(crate) fn translation(&self, id: u16) -> abi::TerminatedText {
        // SAFETY: The platform and the fixture both lend static translations.
        unsafe { self.translate_terminated(id) }
    }
    pub(crate) fn label(&self, id: u16) -> Label<'_> {
        // SAFETY: the platform and the fixture both lend static translations
        // (abi::Resources::translate_terminated). Shorten that loan to self.
        let wire = self.translation(id).text();
        Label {
            wire,
            loan: core::marker::PhantomData,
        }
    }
}
