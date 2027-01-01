use super::{BLOCK, SLOT_SIZE, Target, UpdateError};
use crate::{Error, Result, format::word};
use embedded_io_async::Read;
use sha2::{Digest, Sha256};

// The product accepts untagged images. Reject a different complete board
// tag even when the needle or the board name crosses a segment boundary.
#[derive(Default)]
struct BoardTag {
    matched: usize,
    name: [u8; 23],
    len: usize,
}

impl BoardTag {
    fn feed(&mut self, data: &[u8], board: &[u8]) -> Result<()> {
        const PREFIX: &[u8] = b"CROSSPOINT-BOARD-V1:";
        for &byte in data {
            if self.matched < PREFIX.len() {
                if byte == PREFIX[self.matched] {
                    self.matched += 1;
                } else {
                    self.matched = usize::from(byte == PREFIX[0]);
                }
            } else if byte == b';' {
                if &self.name[..self.len] != board {
                    return Err(Error::Board);
                }
                self.matched = 0;
                self.len = 0;
            } else if self.len < self.name.len() && byte.is_ascii_graphic() {
                self.name[self.len] = byte;
                self.len += 1;
            } else {
                self.matched = 0;
                self.len = 0;
            }
        }
        Ok(())
    }
}

pub(super) async fn transfer<R: Read>(
    target: Target,
    stream: &mut R,
    size: usize,
    buffer: &mut [u8; BLOCK],
    mut emit: impl FnMut(usize, &[u8]) -> Result<()>,
) -> core::result::Result<[u8; 4], UpdateError<R::Error>> {
    if !(65536..=SLOT_SIZE).contains(&size) {
        return Err(Error::Length.into());
    }
    let mut header = [0; 24];
    stream
        .read_exact(&mut header)
        .await
        .map_err(UpdateError::Source)?;
    if header[0] != 0xe9 {
        return Err(Error::Magic.into());
    }
    if !(1..=16).contains(&header[1]) {
        return Err(Error::Segments.into());
    }
    let chip = u16::from_le_bytes([header[12], header[13]]);
    let min = u16::from_le_bytes([header[15], header[16]]);
    let max = u16::from_le_bytes([header[17], header[18]]);
    if chip != target.chip || target.revision < min || (max != 0 && target.revision > max) {
        return Err(Error::Chip.into());
    }
    let mut sha = Sha256::new();
    sha.update(header);
    emit(0, &header)?;
    let mut pos = header.len();
    let mut scanner = BoardTag::default();
    let mut checksum = 0xef;
    for _ in 0..header[1] {
        if pos + 8 > size {
            return Err(Error::Segments.into());
        }
        let mut segment = [0; 8];
        stream
            .read_exact(&mut segment)
            .await
            .map_err(UpdateError::Source)?;
        let mut left = word(&segment[4..]) as usize;
        if left > size - pos - 8 || !left.is_multiple_of(4) {
            return Err(Error::Segments.into());
        }
        sha.update(segment);
        emit(pos, &segment)?;
        pos += 8;
        while left != 0 {
            let len = left.min(BLOCK);
            let bytes = &mut buffer[..len];
            stream
                .read_exact(bytes)
                .await
                .map_err(UpdateError::Source)?;
            scanner.feed(bytes, target.board)?;
            for &byte in bytes.iter() {
                checksum ^= byte;
            }
            sha.update(&*bytes);
            emit(pos, bytes)?;
            pos += len;
            left -= len;
            embassy_futures::yield_now().await;
        }
    }
    let pad = 16 - pos % 16;
    let trailer = if header[23] == 0 { 0 } else { 32 };
    if pos + pad + trailer != size {
        return Err(Error::Length.into());
    }
    let end = &mut buffer[..pad];
    stream.read_exact(end).await.map_err(UpdateError::Source)?;
    if end[pad - 1] != checksum {
        return Err(Error::Checksum.into());
    }
    sha.update(&*end);
    emit(pos, end)?;
    if trailer > 0 {
        let mut expected = [0; 32];
        stream
            .read_exact(&mut expected)
            .await
            .map_err(UpdateError::Source)?;
        if sha.finalize()[..] != expected {
            return Err(Error::Digest.into());
        }
        emit(pos + pad, &expected)?;
    }
    if stream
        .read(&mut buffer[..1])
        .await
        .map_err(|e| UpdateError::Source(embedded_io_async::ReadExactError::Other(e)))?
        != 0
    {
        return Err(Error::Length.into());
    }
    Ok([header[0], header[1], header[2], header[3]])
}
