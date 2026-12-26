// SAFETY(unsafe_code): the render lock protects the native layout and the renderer slot for one pass.
use core::ptr::NonNull;
#[cfg(target_os = "none")]
use core::{mem::MaybeUninit, ptr};

// Both the native SDK and Rust labels use the same borrowed page of indices.
// The native owner supplies eight typed objects per block and frees them in
// reverse construction order within each block. It never decides which to use.
#[repr(C)]
struct Stream {
    len: usize,
    offset: usize,
}

#[repr(C)]
struct Streams {
    labels: Stream,
    metrics: Stream,
}

#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Phase {
    #[expect(dead_code, reason = "Empty only during native construction")]
    Empty,
    Preparing,
    Ready,
    Replaying,
    Failed,
}

#[repr(C)]
pub(super) struct Cursor {
    streams: Option<NonNull<Streams>>,
    pub(super) phase: Phase,
}

#[repr(u8)]
#[derive(Clone, Copy, PartialEq)]
#[allow(dead_code)] // Native SDK queries occur even in builds without Rust label producers.
pub(super) enum Row {
    Label,
    Metric,
    End,
}

impl Cursor {
    pub(super) fn take(&mut self, row: Row) -> Option<usize> {
        let replay = self.phase == Phase::Replaying;
        if !replay && self.phase != Phase::Preparing {
            self.phase = Phase::Failed;
            return None;
        }
        // SAFETY: the renderer serializes the pass and binds these counters
        // to one stable, native layout until the enclosing owner drops.
        let streams = unsafe { self.streams?.as_mut() };
        let stream = match row {
            Row::Label => &mut streams.labels,
            Row::Metric => &mut streams.metrics,
            Row::End => {
                if replay
                    && (streams.labels.offset != streams.labels.len
                        || streams.metrics.offset != streams.metrics.len)
                {
                    self.phase = Phase::Failed;
                    return None;
                }
                self.phase = Phase::Ready;
                return Some(0);
            }
        };
        let position = if replay {
            if stream.offset == stream.len {
                self.phase = Phase::Failed;
                return None;
            }
            &mut stream.offset
        } else {
            &mut stream.len
        };
        let index = *position;
        *position += 1;
        Some(index)
    }
}

// An SDK widget can interleave with Rust labels in the same pass. SIZE_MAX
// cannot be a valid row: every row occupies at least one byte of the layout.
#[no_mangle]
extern "C" fn xp_prepared_take(cursor: &mut Cursor, row: Row) -> usize {
    cursor.take(row).unwrap_or(usize::MAX)
}

#[cfg(target_os = "none")]
extern "C" {
    fn xp_native_prepared_open(storage: *mut usize) -> Option<NonNull<Cursor>>;
    fn xp_native_prepared_close(cursor: NonNull<Cursor>, owned: bool);
}

// Definition decorations need a stable owner across optional branches.
// Viewer hints instead lend the same four words from their plane traversal.
#[cfg(target_os = "none")]
pub(in crate::app) struct Pass<'a> {
    cursor: NonNull<Cursor>,
    owned: bool,
    _loan: core::marker::PhantomData<&'a mut [usize; 4]>,
}

#[cfg(target_os = "none")]
impl<'a> Pass<'a> {
    pub(in crate::app) unsafe fn prepare(
        mut storage: Option<&'a mut MaybeUninit<[usize; 4]>>,
    ) -> Option<Self> {
        let address = storage
            .as_mut()
            .map_or(ptr::null_mut(), |p| p.as_mut_ptr().cast());
        let cursor = xp_native_prepared_open(address)?;
        Some(Self {
            cursor,
            owned: storage.is_none(),
            _loan: core::marker::PhantomData,
        })
    }

    pub(in crate::app) fn next(&self) -> Option<()> {
        // SAFETY: the locked traversal is between strips. No label is borrowed.
        let (cursor, streams) = unsafe {
            let cursor = &mut *self.cursor.as_ptr();
            cursor.take(Row::End)?;
            let streams = cursor.streams?.as_mut();
            (cursor, streams)
        };
        streams.labels.offset = 0;
        streams.metrics.offset = 0;
        cursor.phase = Phase::Replaying;
        Some(())
    }

    pub(in crate::app) fn finish(self) -> Option<()> {
        // SAFETY: consuming the guard ends the last visit before restoration.
        unsafe { &mut *self.cursor.as_ptr() }
            .take(Row::End)
            .map(|_| ())
    }
}

#[cfg(target_os = "none")]
impl Drop for Pass<'_> {
    fn drop(&mut self) {
        // SAFETY: restore the enclosing renderer pointer before releasing
        // storage. The viewer's lent slot stays live through destruction.
        unsafe { xp_native_prepared_close(self.cursor, self.owned) };
    }
}
