//! File failure and lifetime controls. The dense PNG matrix is in
//! test/png_loan/overlay.py so that it can also link the production painter.
#![forbid(unsafe_code)]
use std::io::Read;
use xp_core::image::overlay::*;

const KEY: Key = Key {
    width: 792,
    height: 528,
    orientation: 3,
    crop: false,
    path_hash: 55,
    size: 80,
    modified: 9,
    source_crc: 17,
};
const SIZE: usize = 99 * 528;
fn fixture(budget: usize) -> Vec<u8> {
    let mut file = Vec::new();
    file.try_reserve_exact(SIZE * 3 + 36).unwrap();
    let passes = convert(
        KEY,
        budget,
        |slice| {
            for y in 0..528 {
                let row = slice.row(y).unwrap();
                row.coverage.unwrap().fill(0xf0);
                row.levels.fill(0b00011011);
            }
            Ok(())
        },
        |chunk| {
            file.extend_from_slice(chunk);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(passes, 528usize.div_ceil(budget / 297));
    file
}
fn captured(key: Key) -> Plane {
    Plane::capture(key, |_, _, b| {
        b.fill(0xab);
        Ok(())
    })
    .unwrap()
}
fn read(p: Plane, pass: Pass, mut file: &[u8]) -> Result<Ready> {
    p.compose(pass, file.len(), |dst| {
        file.read_exact(dst).map_err(|_| Error::Io)
    })
}

#[test]
fn balanced_slices_match_and_page_is_filled_once() {
    let file = fixture(3 * SIZE);
    for budget in [3 * SIZE / 2, 3 * SIZE / 4, 3 * SIZE / 8, 297 * 17] {
        assert!(file == fixture(budget));
    }
    assert_eq!(&file[..12], b"OVLF\x01\0\x18\x03\x10\x02\x03\0");
    assert_eq!(&file[32..35], &[0xf0, 0x50, 0x30]);
    let mut next = 0;
    let mut p = Plane::capture(KEY, |y, n, out| {
        assert_eq!(y, next);
        next += n;
        out.fill(0xab);
        Ok(())
    })
    .unwrap();
    assert_eq!(next, 528);
    for (pass, byte) in [
        (Pass::Low, 0x5b),
        (Pass::High, 0x3b),
        (Pass::MixedHigh, 0x3b),
        (Pass::Base, 0x1b),
        (Pass::RelativeLow, 0x40),
        (Pass::RelativeHigh, 0x60),
    ] {
        let ready = read(p, pass, &file).unwrap();
        if matches!(pass, Pass::MixedHigh) {
            assert_eq!(ready.relative_ones(), 2 * SIZE as u32);
        }
        for first in (0..528).step_by(80).rev() {
            assert!(ready
                .band(first, 80.min(528 - first))
                .unwrap()
                .iter()
                .all(|b| *b == byte));
        }
        p = ready.reuse();
    }
    assert!(matches!(read(p, Pass::Base, &file), Err(Error::Order)));
}

#[test]
fn takes_over_seven_blocks_and_hides_unused_tail() {
    let file = fixture(3 * SIZE / 4);
    let bands = vec![vec![255; 7920]; 7];
    let pointers: [_; 7] = std::array::from_fn(|i| bands[i].as_ptr());
    let mut p = Plane::from_bands(KEY, bands).unwrap();
    for pass in [Pass::Low, Pass::High] {
        let ready = read(p, pass, &file).unwrap();
        for (i, ptr) in pointers.iter().enumerate() {
            let band = ready.band(i * 80, 80.min(528 - i * 80)).unwrap();
            assert_eq!(band.as_ptr(), *ptr);
            assert_eq!(
                band[0],
                if matches!(pass, Pass::Low) {
                    0x5f
                } else {
                    0x3f
                }
            );
        }
        assert_eq!(ready.band(480, 49), Err(Error::Geometry));
        p = ready.reuse();
    }
    assert!(matches!(
        Plane::from_bands(KEY, vec![vec![0; 7920]; 6]),
        Err(Error::Page)
    ));
}

#[test]
fn no_partial_or_stale_file_produces_a_ready_plane() {
    let mut file = fixture(SIZE);
    for n in [0, 31, 32, 33, 7900, file.len() - 4, file.len() - 1] {
        assert!(matches!(
            read(captured(KEY), Pass::Low, &file[..n]),
            Err(Error::Length)
        ));
    }
    for key in [
        Key {
            path_hash: 0,
            ..KEY
        },
        Key { size: 8, ..KEY },
        Key { modified: 1, ..KEY },
        Key {
            source_crc: 1,
            ..KEY
        },
        Key {
            orientation: 1,
            ..KEY
        },
        Key { crop: true, ..KEY },
    ] {
        assert!(matches!(
            read(captured(key), Pass::Low, &file),
            Err(Error::Stale)
        ));
    }
    for pos in [0, 4, 6, 8, 32, 65536, file.len() - 1] {
        file[pos] ^= 1;
        let error = read(captured(KEY), Pass::Low, &file).err().unwrap();
        assert_eq!(
            error,
            if pos < 32 {
                Error::Stale
            } else {
                Error::Corrupt
            }
        );
        file[pos] ^= 1;
    }
    let p = read(captured(KEY), Pass::Low, &file).unwrap().reuse();
    let mut short = &file[..file.len() - 1];
    assert!(matches!(
        p.compose(Pass::High, file.len(), |out| short
            .read_exact(out)
            .map_err(|_| Error::Io)),
        Err(Error::Io)
    ));
}

#[test]
fn refusals_reach_the_caller() {
    assert_eq!(
        convert(KEY, 296, |_| Ok(()), |_| panic!()),
        Err(Error::Memory)
    );
    assert_eq!(
        convert(KEY, SIZE, |_| Err(Error::Decode), |_| Ok(())),
        Err(Error::Decode)
    );
    assert_eq!(
        convert(KEY, SIZE, |_| Err(Error::Memory), |_| Ok(())),
        Err(Error::Memory)
    );
    assert_eq!(
        convert(KEY, SIZE, |_| Ok(()), |_| Err(Error::Io)),
        Err(Error::Io)
    );
    let mut writes = 0;
    assert_eq!(
        convert(
            KEY,
            SIZE,
            |_| Ok(()),
            |_| {
                writes += 1;
                if writes == 12 {
                    Err(Error::Io)
                } else {
                    Ok(())
                }
            }
        ),
        Err(Error::Io)
    );
    assert_eq!(writes, 12);
    assert!(matches!(
        Plane::capture(KEY, |_, _, _| Err(Error::Page)),
        Err(Error::Page)
    ));
}

#[test]
fn png_identity_skips_data_but_includes_every_chunk_crc() {
    // Same length, FAT timestamp, first and last 4096 bytes. Even with
    // text following IDAT the fingerprint sees the changed image CRC.
    fn picture(value: u8) -> Vec<u8> {
        let mut file = vec![0; 8];
        for (kind, data) in [
            (b"IHDR", vec![0; 13]),
            (b"IDAT", vec![0; 5000]),
            (b"IDAT", vec![value; 1]),
            (b"tEXt", vec![0; 5000]),
            (b"IEND", vec![]),
        ] {
            file.extend_from_slice(&(data.len() as u32).to_be_bytes());
            file.extend_from_slice(kind);
            file.extend_from_slice(&data);
            file.extend_from_slice(
                &xp_core::crc32_extend(xp_core::crc32(kind), &data).to_be_bytes(),
            );
        }
        file
    }
    fn walk(file: &[u8]) -> Result<u32> {
        let mut reads = Vec::new();
        let hash = fingerprint(file.len() as u32, |pos, bytes| {
            let at = pos as usize;
            reads.push((at, bytes.len()));
            bytes.copy_from_slice(file.get(at..at + bytes.len()).ok_or(Error::Io)?);
            Ok(())
        })?;
        assert_eq!(
            reads,
            [
                (8, 8),
                (29, 12),
                (5041, 12),
                (5054, 12),
                (10066, 12),
                (10078, 4)
            ]
        );
        Ok(hash)
    }
    let mut first = picture(1);
    let other = picture(2);
    let tail = first.len() - 4096;
    assert_eq!(first[..4096], other[..4096]);
    assert_eq!(first[tail..], other[tail..]);
    assert_ne!(walk(&first).unwrap(), walk(&other).unwrap());
    assert!(walk(&first[..first.len() - 1]).is_err());
    first[33..37].fill(255);
    assert_eq!(walk(&first), Err(Error::Length));
}
