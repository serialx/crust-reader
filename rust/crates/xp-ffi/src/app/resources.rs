extern crate alloc;

use super::abi;
use alloc::{collections::TryReserveError, vec::Vec};
use core::{ffi::c_void, ptr::NonNull};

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
        target_os = "none",
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    pub(crate) fn allocated_bytes(&self) -> usize {
        self.bytes.capacity()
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

    pub fn wire(&self) -> abi::Text {
        if self.bytes.is_empty() {
            abi::Text::from_terminated(b"\0")
        } else {
            abi::Text::from_terminated(&self.bytes)
        }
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
    data: NonNull<u8>,
    len: usize,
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
        Some(Self {
            data: NonNull::new(data)?,
            len,
            domain,
            services,
        })
    }

    pub(crate) fn as_ptr(&self) -> *mut u8 {
        self.data.as_ptr()
    }

    pub fn allocate(
        services: &'static abi::Resources,
        domain: abi::MemoryDomain,
        len: usize,
    ) -> Option<Self> {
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

    pub fn len(&self) -> usize {
        self.len
    }

    fn span(&self, offset: usize, bytes: usize) -> Option<*mut u8> {
        if bytes == 0 || offset.checked_add(bytes)? > self.len {
            return None;
        }
        Some(unsafe { self.data.as_ptr().add(offset) })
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

impl Drop for Buffer {
    fn drop(&mut self) {
        unsafe { (self.services.buffer_release)(self.domain, self.data.as_ptr()) };
    }
}

pub struct Bitmap {
    object: NonNull<c_void>,
    services: &'static abi::Resources,
}

impl Bitmap {
    #[cfg(any(test, all(feature = "display-uc8253", target_os = "none")))]
    pub(super) fn handle(&self) -> *mut c_void {
        self.object.as_ptr()
    }

    pub fn open(services: &'static abi::Resources, path: &Text) -> Option<Self> {
        Some(Self {
            object: NonNull::new(unsafe { (services.bitmap_open)(path.wire()) })?,
            services,
        })
    }

    pub fn info(&self) -> abi::BitmapInfo {
        unsafe { (self.services.bitmap_info)(self.object.as_ptr()) }
    }

    pub fn draw(&mut self, rect: xp_ui::scene::Rect, shift: i32) -> bool {
        unsafe { (self.services.bitmap_draw)(self.object.as_ptr(), rect, shift) != 0 }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe { (self.services.bitmap_close)(self.object.as_ptr()) };
    }
}

pub struct Library {
    object: NonNull<c_void>,
    services: &'static abi::Resources,
}

impl Library {
    pub fn open(services: &'static abi::Resources) -> Option<Self> {
        Some(Self {
            object: NonNull::new(unsafe { (services.library_open)() })?,
            services,
        })
    }

    /// Native ordinals are u16; MAX denotes an index that did not open.
    pub fn count(&self) -> Option<u32> {
        let count = unsafe { (self.services.library_count)(self.object.as_ptr()) };
        (count != u32::MAX).then_some(count)
    }

    pub fn row(&mut self, row: u32, metadata: bool) -> Result<Option<Recent>, ()> {
        struct Capture(Option<Recent>, bool);
        unsafe extern "C" fn sink(context: *mut c_void, book: *const abi::Book) -> u8 {
            let capture = unsafe { &mut *context.cast::<Capture>() };
            capture.0 = unsafe { book.as_ref().and_then(|book| Recent::copy(book)) };
            capture.1 = capture.0.is_none();
            u8::from(!capture.1)
        }
        let mut capture = Capture(None, false);
        let status = unsafe {
            (self.services.library_row)(
                self.object.as_ptr(),
                row,
                u8::from(metadata),
                sink,
                (&mut capture as *mut Capture).cast(),
            )
        };
        if status > 1 || capture.1 {
            Err(())
        } else {
            Ok(capture.0)
        }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        unsafe { (self.services.library_close)(self.object.as_ptr()) };
    }
}

impl abi::Resources {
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
        facts.edge_buttons != 0
    }

    pub unsafe fn translate(&self, id: u16) -> abi::Text {
        #[cfg(any(test, feature = "app-test"))]
        {
            (self.translate)(id)
        }
        #[cfg(not(any(test, feature = "app-test")))]
        {
            let text = xp_core::i18n::get((self.language)(), id);
            abi::Text::from_bytes(core::ffi::CStr::from_ptr(text).to_bytes())
        }
    }
    pub unsafe fn text_width(&self, text: abi::Text, font: i32, style: u8) -> i32 {
        #[cfg(any(test, feature = "app-test"))]
        {
            (self.text_width)(text, font, style)
        }
        #[cfg(not(any(test, feature = "app-test")))]
        {
            let provider =
                crate::font_registry::xp_font_registry_provider(self.font_owner.get().cast());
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
