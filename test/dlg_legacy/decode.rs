#![forbid(unsafe_code)]
//! Read undamaged ECC-L matrices without using the encoder's placement,
//! capacity or mode logic. Stop at the last data word, before parity.
fn data_words(bitmap: &[u8], version: u8) -> Vec<u8> {
    // Alignment centres and (block count, data words per block) from the QR tables.
    let (centres, groups): (&[usize], &[(usize, usize)]) = match version {
        4 => (&[6, 26], &[(1, 80)]),
        10 => (&[6, 28, 50], &[(2, 68), (2, 69)]),
        20 => (&[6, 34, 62, 90], &[(3, 107), (5, 108)]),
        30 => (&[6, 26, 52, 78, 104, 130], &[(5, 115), (10, 116)]),
        40 => (&[6, 30, 58, 86, 114, 142, 170], &[(19, 118), (6, 119)]),
        _ => panic!("unexpected version {version}"),
    };
    let n = 17 + 4 * usize::from(version);
    let dark = |x: usize, y: usize| {
        let pos = x + n * y;
        bitmap[pos / 8] & (128 >> (pos % 8)) != 0
    };
    let mut format = 0;
    for i in 0..15 {
        let bit = if i < 8 {
            dark(n - 1 - i, 8)
        } else {
            dark(8, n - 15 + i)
        };
        format |= usize::from(bit) << i;
    }
    let mask = [
        0x77c4, 0x72f3, 0x7daa, 0x789d, 0x662f, 0x6318, 0x6c41, 0x6976,
    ]
    .iter()
    .position(|&v| v == format)
    .expect("ECC-L format");
    let reserved = |x: usize, y: usize| {
        if x == 6
            || y == 6
            || (x < 9 && y < 9)
            || (x < 9 && y >= n - 8)
            || (y < 9 && x >= n - 8)
            || (version >= 7 && ((x < 6 && y >= n - 11) || (y < 6 && x >= n - 11)))
        {
            return true;
        }
        centres.iter().any(|&cx| {
            x.abs_diff(cx) <= 2
                && centres.iter().any(|&cy| {
                    y.abs_diff(cy) <= 2
                        && !((cx == 6 && (cy == 6 || cy == n - 7)) || (cy == 6 && cx == n - 7))
                })
        })
    };
    let mut blocks: Vec<_> = groups
        .iter()
        .flat_map(|&(count, len)| vec![vec![0u8; len]; count])
        .collect();
    let mut bits = Vec::new();
    let mut right = n - 1;
    let mut up = true;
    while right > 0 {
        if right == 6 {
            right -= 1;
        }
        for row in 0..n {
            let y = if up { n - 1 - row } else { row };
            for x in [right, right - 1] {
                if reserved(x, y) {
                    continue;
                }
                let product = x * y;
                let invert = match mask {
                    0 => (x + y) % 2,
                    1 => y % 2,
                    2 => x % 3,
                    3 => (x + y) % 3,
                    4 => (y / 2 + x / 3) % 2,
                    5 => product % 2 + product % 3,
                    6 => (product % 2 + product % 3) % 2,
                    _ => (product % 3 + (x + y) % 2) % 2,
                };
                bits.push(u8::from(dark(x, y) ^ (invert == 0)));
            }
        }
        up = !up;
        right = right.saturating_sub(2);
    }
    let mut words = bits
        .chunks_exact(8)
        .map(|b| b.iter().fold(0, |a, &v| 2 * a + v));
    for i in 0..blocks.last().unwrap().len() {
        for block in &mut blocks {
            if let Some(dst) = block.get_mut(i) {
                *dst = words.next().unwrap();
            }
        }
    }
    blocks.concat()
}

pub fn decode(bitmap: &[u8], version: u8) -> Option<Vec<u8>> {
    let data = data_words(bitmap, version);
    let mut bits = data
        .iter()
        .flat_map(|b| (0..8).rev().map(move |i| usize::from((b >> i) & 1)));
    let mut read = |count: usize| (0..count).try_fold(0, |a, _| Some(2 * a + bits.next()?));
    let mode = read(4)?;
    let group = match version {
        4 => 0,
        10 | 20 => 1,
        _ => 2,
    };
    let mut out = Vec::new();
    match mode {
        1 => {
            let count = read([10, 12, 14][group])?;
            while out.len() < count {
                let width = (count - out.len()).min(3);
                let value = read([0, 4, 7, 10][width])?;
                out.extend(format!("{value:0width$}").bytes());
            }
        }
        2 => {
            let alphabet = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
            let count = read([9, 11, 13][group])?;
            for _ in 0..count / 2 {
                let value = read(11)?;
                out.push(*alphabet.get(value / 45)?);
                out.push(*alphabet.get(value % 45)?);
            }
            if count % 2 != 0 {
                out.push(*alphabet.get(read(6)?)?);
            }
        }
        4 => {
            for _ in 0..read([8, 16, 16][group])? {
                out.push(read(8)? as u8);
            }
        }
        _ => return None,
    }
    Some(out)
}
