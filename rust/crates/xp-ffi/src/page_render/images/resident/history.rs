//! Identities of the illustrations in the last completed reader page. The render lock owns this descriptor.
use super::*;
#[cfg(target_os = "none")]
use core::sync::atomic::{AtomicPtr, Ordering};

pub(crate) enum Fingerprints {
    Empty,
    Several(Vec<u32>),
}

impl Fingerprints {
    pub(crate) fn collect(
        count: usize,
        mut at: impl FnMut(usize) -> Result<u32, LoadError>,
    ) -> Result<Self, LoadError> {
        match count {
            0 => Ok(Self::Empty),
            _ => {
                let mut values = Vec::new();
                values
                    .try_reserve_exact(count)
                    .map_err(|_| LoadError::Allocation)?;
                for index in 0..count {
                    values.push(at(index)?);
                }
                Ok(Self::Several(values))
            }
        }
    }
}

#[cfg(target_os = "none")]
#[repr(C)]
pub(crate) struct ReaderImages {
    pub(crate) reader: *mut c_void,
    pub(crate) values: *mut u32,
    pub(crate) count: u32,
    layout: u32,
    committed_peer: [u8; 32],
}
#[cfg(target_os = "none")]
impl ReaderImages {
    pub(crate) fn new(reader: *mut c_void) -> Self {
        Self {
            reader,
            values: ptr::null_mut(),
            count: 0,
            layout: 0,
            committed_peer: [0; 32],
        }
    }
}

/// The registry of the open reader (app/epub/render/pages.rs), which starts with
/// this descriptor. Null while no resident page is open. The render lock guards it.
#[cfg(target_os = "none")]
pub(crate) static REGISTRY: AtomicPtr<ReaderImages> = AtomicPtr::new(ptr::null_mut());
#[cfg(target_os = "none")]
fn registry() -> *mut ReaderImages {
    REGISTRY.load(Ordering::Relaxed)
}

// The caller holds the render lock and has already admitted this reader's registry.
#[cfg(target_os = "none")]
pub(crate) unsafe fn committed_peer() -> Option<*mut [u8; 32]> {
    let registry = registry().as_mut()?;
    Some(&raw mut registry.committed_peer)
}

pub(crate) fn publish_peer(_peer: Option<[u8; 32]>) {
    #[cfg(target_os = "none")]
    if let Some(value) = _peer {
        unsafe {
            if let Some(slot) = committed_peer() {
                slot.write(value);
            }
        }
    }
}

// The reader owns the array on a multiple-image page. The scalar lives in ImageReceipt.
pub(crate) fn publish(layout: u32, values: Fingerprints) {
    #[cfg(target_os = "none")]
    unsafe {
        let Some(record) = registry().as_mut() else {
            return;
        };
        if !record.values.is_null() {
            drop(alloc::boxed::Box::from_raw(ptr::slice_from_raw_parts_mut(
                record.values,
                record.count as usize,
            )));
        }
        record.layout = layout;
        record.values = ptr::null_mut();
        record.count = 0;
        if let Fingerprints::Several(values) = values {
            record.count = values.len() as u32;
            record.values = alloc::boxed::Box::into_raw(values.into_boxed_slice()).cast();
        }
    }
    #[cfg(not(target_os = "none"))]
    let _ = (layout, values);
}

pub(super) fn expected(
    layout: u32,
    index: usize,
    count: usize,
    single: Option<u32>,
) -> Option<u32> {
    if count == 1 && single.is_some() {
        return single;
    }
    #[cfg(target_os = "none")]
    unsafe {
        let record = registry().as_ref()?;
        if count == 1 {
            return crate::app::reader_image_fingerprint(record.reader, layout);
        }
        if layout == record.layout && count == record.count as usize && index < count {
            return Some(*record.values.add(index));
        }
    }
    #[cfg(not(target_os = "none"))]
    let _ = (layout, index);
    None
}
