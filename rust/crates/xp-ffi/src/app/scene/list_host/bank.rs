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
    pub fn descriptor(&self) -> &T {
        &self.descriptor
    }
}

// Never expose an &mut descriptor to safe clients. A replacement could
// substitute unrelated, unsealed strings. The recording kernel alone may
// update the command range and the four mapped hints.
impl<T> Sealed<'_, &mut T> {
    pub fn descriptor_ptr(&mut self) -> *mut T {
        core::ptr::from_mut(self.descriptor)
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
