//! Operator-only preflight. Never enabled by a shipping or normal control
//! build. Only touch the first eight blocks of the known 1 MiB test file,
//! after checking every byte through the filesystem and the raw prefix.
use super::Card;
use crate::sd::{BlockDevice, BlockWrite};
use sha2::{Digest, Sha256};

const FIXTURE: &str = "/emb1/check.bin";
// SHAKE256("emb1d public SD read test", 1048576), hashed with SHA256.
const DIGEST: [u8; 32] = [
    237, 29, 41, 181, 69, 219, 101, 22, 208, 22, 213, 148, 232, 152, 87, 27, 115, 132, 243, 169,
    226, 145, 20, 21, 137, 7, 173, 121, 27, 92, 76, 45,
];

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Open,
    Length,
    Transfer,
    Digest,
    Location,
    Pattern,
    Restore,
}

type Prefix = [[u8; 512]; 8];

async fn check_file<D: BlockWrite>(card: &mut Card<D>, buf: &mut Prefix) -> Result<u32, Failure> {
    let id = card.open(FIXTURE, 0).await.map_err(|_| Failure::Open)?;
    let result = async {
        if card.size(id) != 1 << 20 {
            return Err(Failure::Length);
        }
        let cluster = card.metadata(id).await.map_err(|_| Failure::Location)?.0;
        let start = card
            .geometry
            .start::<D::Error>(cluster)
            .map_err(|_| Failure::Location)?;
        let mut hash = Sha256::new();
        let mut scratch = [0u8; 512];
        for i in 0..2048 {
            let data = buf.get_mut(i).unwrap_or(&mut scratch);
            if !matches!(card.read(id, data).await, Ok(512)) {
                return Err(Failure::Transfer);
            }
            hash.update(data);
        }
        if hash.finalize()[..] != DIGEST {
            return Err(Failure::Digest);
        }
        Ok(start)
    }
    .await;
    card.close(id).await.map_err(|_| Failure::Transfer)?;
    result
}

async fn matches<D: BlockDevice>(media: &mut D, first: u32, prefix: &Prefix) -> bool {
    let mut buf = [0; 512];
    for (i, expected) in prefix.iter().enumerate() {
        if media.read_block(first + i as u32, &mut buf).await.is_err() || buf != *expected {
            return false;
        }
    }
    true
}

fn pattern(i: usize) -> [u8; 512] {
    let mut data = [0; 512];
    data[64..128].fill(255);
    for (j, b) in data.iter_mut().enumerate().skip(128) {
        *b = (73 * j + 29 * i) as u8;
    }
    data
}

async fn exercise(
    media: &mut impl BlockWrite,
    first: u32,
    original: &Prefix,
) -> Result<(), Failure> {
    let end = media.num_blocks().await.map_err(|_| Failure::Location)?;
    if first == 0 || first > end.saturating_sub(8) || !matches(media, first, original).await {
        return Err(Failure::Location);
    }
    let mut ok = true;
    for i in 0..8 {
        if media
            .write_block(first + i, &pattern(i as usize))
            .await
            .is_err()
        {
            ok = false;
            break;
        }
    }
    let mut buf = [0u8; 512];
    for i in 0..8 {
        ok &= media.read_block(first + i, &mut buf).await.is_ok() && buf == pattern(i as usize);
    }
    // Even a failed CMD24 may have changed the card. Restore every block
    // and re-read before returning any error to the operator.
    let mut restored = true;
    for (i, data) in original.iter().enumerate() {
        restored &= media.write_block(first + i as u32, data).await.is_ok();
    }
    if !matches(media, first, original).await || !restored {
        return Err(Failure::Restore);
    }
    if !ok {
        return Err(Failure::Pattern);
    }
    Ok(())
}

pub async fn run<D: BlockWrite>(
    card: &mut Card<D>,
    mut read_pass: impl FnMut(usize),
) -> Result<(), Failure> {
    let mut original = [[0; 512]; 8];
    let mut first = 0;
    for pass in 1..=8 {
        first = check_file(card, &mut original).await?;
        read_pass(pass);
    }
    exercise(&mut card.media, first, &original).await?;
    check_file(card, &mut original).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use embassy_futures::block_on;

    struct Probe {
        data: Prefix,
        fail: usize,
        writes: usize,
    }
    impl BlockDevice for Probe {
        type Error = ();
        async fn num_blocks(&mut self) -> Result<u32, ()> {
            Ok(10)
        }
        async fn read_block(&mut self, n: u32, block: &mut [u8; 512]) -> Result<(), ()> {
            *block = self.data[(n - 2) as usize];
            Ok(())
        }
    }
    impl BlockWrite for Probe {
        async fn write_block(&mut self, n: u32, block: &[u8; 512]) -> Result<(), ()> {
            self.writes += 1;
            if self.writes == self.fail {
                return Err(());
            }
            self.data[(n - 2) as usize] = *block;
            Ok(())
        }
    }

    #[test]
    fn wrong_prefix_and_overflow_are_read_only() {
        let mut probe = Probe {
            data: [[5; 512]; 8],
            fail: 0,
            writes: 0,
        };
        for first in [0, 2, 3, u32::MAX] {
            assert_eq!(
                block_on(exercise(&mut probe, first, &[[9; 512]; 8])),
                Err(Failure::Location)
            );
        }
        assert_eq!(probe.writes, 0);
    }
    #[test]
    fn interrupted_test_write_still_restores_all_eight() {
        for fail in 0..=16 {
            let data = [[5; 512]; 8];
            let mut probe = Probe {
                data,
                fail,
                writes: 0,
            };
            let outcome = block_on(exercise(&mut probe, 2, &data));
            match fail {
                0 => assert_eq!(outcome, Ok(())),
                1..=8 => assert_eq!(outcome, Err(Failure::Pattern)),
                _ => {
                    assert_eq!(outcome, Err(Failure::Restore));
                    continue;
                }
            }
            assert_eq!(probe.data, data);
        }
    }
}
