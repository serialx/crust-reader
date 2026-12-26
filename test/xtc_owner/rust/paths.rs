#![forbid(unsafe_code)]

#[path = "../../../rust/crates/xp-ffi/src/book_io/xtc/path.rs"]
mod path;

fn main() {
    let mut path = path::Path::new();
    assert_eq!(
        path.image(b"/cache", false, 0).unwrap(),
        b"/cache/cover.bmp\0"
    );
    let planted = std::env::args().nth(2).is_some();
    let data = std::fs::read(std::env::args().nth(1).unwrap()).unwrap();
    let page = path::progress(b"/cache", |name, prefix| {
        let path = std::ffi::CStr::from_bytes_with_nul(name)
            .unwrap()
            .to_str()
            .unwrap();
        println!("io open-read {path} 0 0");
        println!("io read {path} {} 0", prefix.len());
        let count = prefix.len().min(data.len());
        prefix[..count].copy_from_slice(&data[..count]);
        println!("io close {path} 0 0");
        (count == prefix.len()) != planted
    });
    println!(
        "progress {} {}",
        u8::from(page.is_some()),
        page.unwrap_or_default()
    );
}

#[test]
fn every_cache_length_and_signed_height() {
    let mut path = path::Path::new();
    for len in 0..=96 {
        let cache = "a".repeat(len);
        for height in [i32::MIN, -10, -1, 0, 9, 10, 99, 100, i32::MAX] {
            assert_eq!(
                path.image(cache.as_bytes(), true, height).unwrap(),
                format!("{cache}/thumb_{height}.bmp\0").as_bytes()
            );
            assert_eq!(
                path.image(cache.as_bytes(), false, height).unwrap(),
                format!("{cache}/cover.bmp\0").as_bytes()
            );
        }
    }
}
