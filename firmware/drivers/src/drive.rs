//! Raw card handoff. UsbMassStorage.cpp:105-145, 168-182, 209-254.
//! The filesystem must give up the disk before a host can take it.
use crate::sd::BlockWrite;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};
use embassy_usb::{
    Handler,
    class::msc::device::{AsyncBlockDevice, Config},
};

pub fn inquiry() -> Config {
    Config::new()
        .vendor_id("FreeInk")
        .product_id("SD Card")
        .product_revision_level("1.0")
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Idle = 0,
    Waiting,
    Connected,
    Ejected,
    Disconnected,
    IoError,
}

pub struct Session {
    status: AtomicU8,
    suspended: AtomicBool,
    busy: AtomicBool,
}

impl Session {
    pub const fn idle() -> Self {
        Self {
            status: AtomicU8::new(0),
            suspended: AtomicBool::new(false),
            busy: AtomicBool::new(false),
        }
    }
    pub fn status(&self) -> Status {
        match self.status.load(SeqCst) {
            1 => Status::Waiting,
            2 => Status::Connected,
            3 => Status::Ejected,
            4 => Status::Disconnected,
            5 => Status::IoError,
            _ => Status::Idle,
        }
    }
    pub fn busy(&self) -> bool {
        self.busy.load(SeqCst)
    }
    pub fn suspended(&self) -> bool {
        self.suspended.load(SeqCst)
    }
    pub fn eject(&self) {
        self.status.store(Status::Ejected as u8, SeqCst);
    }
    pub async fn attach<'a, D: BlockWrite>(&'a self, mut disk: D) -> Option<Medium<'a, D>> {
        let count = disk.num_blocks().await.ok()?;
        if count == 0 {
            return None;
        }
        self.suspended.store(false, SeqCst);
        self.status.store(Status::Waiting as u8, SeqCst);
        Some(Medium {
            disk,
            count,
            session: self,
        })
    }
}

impl Handler for &Session {
    fn configured(&mut self, connected: bool) {
        match (self.status(), connected) {
            (Status::Waiting | Status::Disconnected, true) => {
                self.status.store(Status::Connected as u8, SeqCst)
            }
            (Status::Connected | Status::IoError, false) => {
                self.status.store(Status::Disconnected as u8, SeqCst)
            }
            _ => {}
        }
    }
    fn reset(&mut self) {
        self.configured(false);
    }
    fn enabled(&mut self, enabled: bool) {
        if !enabled {
            self.configured(false);
        }
    }
    fn suspended(&mut self, suspended: bool) {
        self.suspended.store(suspended, SeqCst);
    }
}

pub struct Medium<'a, D> {
    pub disk: D,
    count: u32,
    session: &'a Session,
}

impl<D: BlockWrite> Medium<'_, D> {
    fn begin(&self, lba: u32, length: usize) -> Result<(), ()> {
        if length == 0
            || !length.is_multiple_of(512)
            || lba >= self.count
            || length / 512 > (self.count - lba) as usize
            || self.session.status() == Status::IoError
        {
            return Err(());
        }
        self.session.busy.store(true, SeqCst);
        Ok(())
    }
    fn finish(&self, ok: bool) -> Result<(), ()> {
        self.session.busy.store(false, SeqCst);
        if !ok {
            self.session.status.store(Status::IoError as u8, SeqCst);
            return Err(());
        }
        Ok(())
    }
}

impl<D: BlockWrite> AsyncBlockDevice for Medium<'_, D> {
    type Error = ();
    fn block_count(&self) -> u32 {
        self.count
    }
    fn block_size(&self) -> u32 {
        512
    }
    async fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), ()> {
        self.begin(lba, buf.len())?;
        for (index, block) in buf.as_chunks_mut::<512>().0.iter_mut().enumerate() {
            if self
                .disk
                .read_block(lba + index as u32, block)
                .await
                .is_err()
            {
                return self.finish(false);
            }
        }
        self.finish(true)
    }
    async fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), ()> {
        self.begin(lba, buf.len())?;
        for (index, block) in buf.as_chunks::<512>().0.iter().enumerate() {
            if self
                .disk
                .write_block(lba + index as u32, block)
                .await
                .is_err()
            {
                return self.finish(false);
            }
        }
        self.finish(true)
    }
    async fn flush(&mut self) -> Result<(), ()> {
        // BlockWrite completes programming before it returns. No write-back cache.
        if self.session.status() == Status::IoError {
            Err(())
        } else {
            Ok(())
        }
    }
}
