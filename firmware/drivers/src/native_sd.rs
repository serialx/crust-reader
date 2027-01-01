//! SDMMC uses word-aligned internal buffers (SdmmcBlockDevice.cpp:97-104,
//! 163-185). Always stage one filesystem sector in the executor future.
//! A FatFs buffer can be unaligned or live in PSRAM.
use crate::sd::{BlockDevice, BlockWrite};
use aligned::{A4, Aligned};
use block_device_driver::BlockDevice as Native;

pub struct Slot<B>(pub B);

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Bus(E),
    Size,
}

impl<B: Native<512, Align = A4>> BlockDevice for Slot<B> {
    type Error = Error<B::Error>;

    async fn read_block(&mut self, block: u32, output: &mut [u8; 512]) -> Result<(), Self::Error> {
        let mut sector = [Aligned([0; 512])];
        self.0.read(block, &mut sector).await.map_err(Error::Bus)?;
        output.copy_from_slice(&*sector[0]);
        Ok(())
    }

    async fn num_blocks(&mut self) -> Result<u32, Self::Error> {
        let size = self.0.size().await.map_err(Error::Bus)?;
        if size == 0 || size % 512 != 0 {
            return Err(Error::Size);
        }
        (size / 512).try_into().map_err(|_| Error::Size)
    }
}

impl<B: Native<512, Align = A4>> BlockWrite for Slot<B> {
    async fn write_block(&mut self, block: u32, data: &[u8; 512]) -> Result<(), Self::Error> {
        self.0
            .write(block, &[Aligned(*data)])
            .await
            .map_err(Error::Bus)
    }
}
