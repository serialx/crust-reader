//! The same packed-row sink as probe.rs, with the shipping decoder.
//! Store one file per fixture and replay it over three different pages.
use super::{codec::*, env, fs, image, png, Input, Mode, Page, Pipeline};
use std::io::{Read, Seek, Write};

fn decode(src: &mut Input, key: Key, slice: Slice) -> Result<Slice> {
    let info = png::info(src, Mode::Frame).ok_or(Error::Decode)?;
    let (w, h) = (info.width as i32, info.height as i32);
    let (width, height) = key.logical();
    let (sw, sh) = (width as i32, height as i32);
    let p = xp_ui::boot::placement(w, h, sw, sh, key.crop);
    let config = image::Config {
        x: p.x,
        y: p.y,
        max_width: sw,
        max_height: sh,
        screen_width: sw,
        screen_height: sh,
        crop_x: p.crop_x,
        crop_y: p.crop_y,
        exact: u8::from(p.crop_x > 0. || p.crop_y > 0.),
        dither: 0,
        alpha: 1,
        kind: 0,
    };
    let mut page = Page {
        blocks: Vec::new(),
        plane: None,
        slice: Some(slice),
    };
    let mut decoder = png::Decoder::new(info, Mode::Frame, src).ok_or(Error::Decode)?;
    let mut pipeline = Pipeline::new(config, w, h, false, &mut page).ok_or(Error::Decode)?;
    if !pipeline.prepare(&mut page) {
        return Err(Error::Memory);
    }
    if !decoder.decode(src, |row, _| pipeline.row(row, &mut page)) || !pipeline.success() {
        return Err(Error::Decode);
    }
    page.slice.take().ok_or(Error::Decode)
}

pub fn run() {
    let args: Vec<_> = env::args().collect();
    let mut src = Input(fs::read(&args[1]).unwrap());
    let key = Key {
        width: args[2].parse().unwrap(),
        height: args[3].parse().unwrap(),
        orientation: args[4].parse().unwrap(),
        crop: args[5] == "crop",
        path_hash: xp_core::fnv1a64(args[1].as_bytes()),
        size: src.0.len() as u32,
        source_crc: xp_core::crc32(&src.0),
        modified: 55,
    };
    let stride = key.width as usize / 8;
    let height = key.height as usize;
    let size = stride * height;
    let passes: usize = args[6].parse().unwrap();
    let mut file = fs::File::create("overlay.ovl").unwrap();
    assert_eq!(
        convert(
            key,
            3 * size / passes,
            |slice| decode(&mut src, key, slice),
            |chunk| file.write_all(chunk).map_err(|_| Error::Io)
        )
        .unwrap(),
        passes
    );
    file.flush().unwrap();
    drop(file);
    let mut input = fs::File::open("overlay.ovl").unwrap();
    let length = input.metadata().unwrap().len() as usize;
    assert_eq!(length, 36 + 3 * size);
    for page in ["black", "white", "text"] {
        let raw = fs::read(page).unwrap();
        let expected = fs::read(format!("{page}.dense")).unwrap();
        let mut next = 0;
        let mut plane = Plane::capture(key, |first, count, out| {
            assert_eq!(first, next);
            next += count;
            out.copy_from_slice(&raw[first * stride..next * stride]);
            Ok(())
        })
        .unwrap();
        assert_eq!(next, height);
        drop(raw);
        // Exercise the X3 order first, then overwriting both absolute
        // passes after a base. The final two masks don't preserve the page.
        for (index, pass) in [
            (1, Pass::Low),
            (2, Pass::High),
            (0, Pass::Base),
            (2, Pass::High),
            (1, Pass::Low),
            (3, Pass::RelativeLow),
            (4, Pass::RelativeHigh),
        ] {
            input.rewind().unwrap();
            let ready = plane
                .compose(pass, length, |out| {
                    input.read_exact(out).map_err(|_| Error::Io)
                })
                .unwrap();
            assert_eq!(input.stream_position().unwrap(), length as u64);
            for y in (0..height).step_by(80).rev() {
                let count = 80.min(height - y);
                let band = ready.band(y, count).unwrap();
                let start = index * size + y * stride;
                if let Some(i) = band
                    .iter()
                    .zip(&expected[start..start + band.len()])
                    .position(|(a, b)| a != b)
                {
                    panic!(
                        "{page} {pass:?} at physical byte {}: {} != {}",
                        y * stride + i,
                        band[i],
                        expected[start + i]
                    );
                }
            }
            plane = ready.reuse();
        }
    }
}
