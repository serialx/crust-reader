// SAFETY(unsafe_code): The locked producer vouches for every non-null cell until withdrawal.
//! A producer seals its row slice and the loans of its backing storage together.
//! The stored cells stay thin. Only a frozen loan resolves a cell to text.
use core::ffi::CStr;
use xp_ui::{
    reader_chrome::runtime::RowSlot,
    scene::Error,
    settings::{settings_ffi::DataRow, view::Row},
};

pub struct Sealed<'a, T> {
    entries: &'a [DataRow],
    descriptor: T,
}
#[derive(Clone, Copy)]
pub struct Frozen<'a>(&'a [DataRow]);

impl<'a, T: 'a> Sealed<'a, T> {
    /// # Safety
    /// All present strings in the prefix and descriptor must be terminated and
    /// backed by static data or by the borrowed storage. A published descriptor
    /// stays at its owner address, unmodified until withdrawal under RenderLock.
    /// Lend references to the backing fields, including inline buffers, in
    /// storage. Its lifetime bound prevents moving or swapping those fields
    /// between seal and freeze, even though the references take no space here.
    pub unsafe fn seal(entries: &'a [DataRow], descriptor: T, _storage: impl Copy + 'a) -> Self {
        Self {
            entries,
            descriptor,
        }
    }
    pub fn freeze(&self) -> Frozen<'_> {
        Frozen(self.entries)
    }
    /// Consume the seal to split the two original loans. No mutable
    /// descriptor can be substituted while this seal is in use.
    pub fn into_parts(self) -> (Frozen<'a>, T) {
        (Frozen(self.entries), self.descriptor)
    }
}

impl<'a> Frozen<'a> {
    pub fn prefix(self, n: u16) -> Option<Self> {
        Some(Self(self.0.get(..usize::from(n))?))
    }
    pub fn pointer(self) -> *const DataRow {
        self.0.as_ptr()
    }
    fn data(self, index: u16) -> Result<&'a DataRow, Error> {
        self.0.get(usize::from(index)).ok_or(Error::Invalid)
    }
    pub fn row(self, index: u16) -> Result<Row, Error> {
        self.data(index)?.project(index)
    }
    pub fn icon(self, h: u32) -> Option<usize> {
        let (index, RowSlot::Icon) = RowSlot::decode(h)? else {
            return None;
        };
        (self.data(index).ok()?.icon as usize)
            .checked_sub(1)
            .filter(|&i| i < 6)
    }
    pub fn text(self, h: u32) -> Result<&'a CStr, Error> {
        let (index, slot) = RowSlot::decode(h).ok_or(Error::Invalid)?;
        let row = self.data(index)?;
        let p = match slot {
            RowSlot::Label => row.label,
            RowSlot::Subtitle => row.subtitle,
            RowSlot::Value => row.value,
            RowSlot::Icon => return Err(Error::Invalid),
        };
        if row.label.is_null() || p.is_null() {
            return Err(Error::Invalid);
        }
        // SAFETY: Only seal creates a bank. The storage loan includes this cell.
        Ok(unsafe { CStr::from_ptr(p) })
    }
}

// Only publication constructs Labels, from the current producer or a checked
// replay source. Reborrow its storage for at most this recording pass.
#[cfg(all(feature = "display-uc8253", crust_shipping))]
impl crate::app::scene::list::publication::Labels<'_> {
    pub(in crate::app) fn digits(&self) -> bool {
        // SAFETY: The optional preview belongs to this live descriptor.
        unsafe { self.list().preview.as_ref() }
            .is_some_and(crate::app::status_preview::Preview::digits)
    }
    pub(in crate::app) fn footer(&self) -> [&CStr; 4] {
        self.list().footer.map(|p| {
            // SAFETY: The producer supplies all four terminated hints.
            unsafe { CStr::from_ptr(p) }
        })
    }
    pub(in crate::app) fn caption(&self, index: usize) -> Option<*const core::ffi::c_char> {
        // SAFETY: A present remap table shares the descriptor's backing.
        let captions = unsafe { self.list().remap_captions.as_ref() }?;
        captions.labels.get(index).copied()
    }
    pub(in crate::app) fn rows(&self) -> Option<Frozen<'_>> {
        let list = self.list();
        if list.count == 0 || list.rows.is_null() {
            return None;
        }
        // SAFETY: prepare stored only the checked prefix of the sealed bank.
        Some(Frozen(unsafe {
            core::slice::from_raw_parts(list.rows, usize::from(list.count))
        }))
    }
}

#[cfg(all(feature = "display-uc8253", crust_shipping))]
impl Frozen<'_> {
    pub(in crate::app) fn icon_bits(self, index: usize) -> *const u8 {
        // SAFETY: The static mask table bounds-checks the decoded index.
        unsafe { crate::app::icons::settings_bits(index) }
    }
}
