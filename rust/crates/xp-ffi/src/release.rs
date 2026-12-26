//! JsonSax callbacks. The SDK can report mismatched delimiters, including
//! closing an asset with an array. Keep the two wrapping depths independent.
use core::{
    ffi::{c_char, c_ulong, CStr},
    mem, ptr, slice,
};

#[repr(u8)]
#[derive(Default)]
enum Key {
    #[default]
    None,
    Tag,
    Assets,
    Name,
    Url,
    Size,
}
#[repr(u8)]
#[derive(PartialEq)]
enum Position {
    Root,
    Assets,
    Asset,
}
use Position::*;

#[repr(C)]
pub struct Fields {
    tag: [u8; 32],
    url: [u8; 512],
    name: [u8; 48],
    candidate: [u8; 512],
    wanted: [u8; 48],
    size: usize,
    candidate_size: usize,
    tag_found: bool,
    firmware_found: bool,
    depth: u8,
    asset_depth: u8,
    position: Position,
    key: Key,
}

fn copy(dst: &mut [u8], src: &[u8], exact: bool) {
    if exact && (src.len() >= dst.len() || src.contains(&0)) {
        dst.fill(0);
        return;
    }
    if let Some((end, body)) = dst.split_last_mut() {
        let n = body.len().min(src.len());
        body[..n].copy_from_slice(&src[..n]);
        body[n..].fill(0);
        *end = 0;
    }
}

#[no_mangle]
pub unsafe extern "C" fn xp_release_asset(f: &mut Fields, p: *const u8, n: usize) {
    // SAFETY: the caller passes a non-null C string and its strlen.
    copy(&mut f.wanted, unsafe { slice::from_raw_parts(p, n) }, true);
}

#[no_mangle]
pub unsafe extern "C" fn xp_release_key(f: &mut Fields, p: *const u8, n: usize) {
    // SAFETY: JsonSax keeps the n-byte token buffer live during this callback.
    let key = unsafe { slice::from_raw_parts(p, n) };
    f.key = match f.position {
        Root if f.depth == 1 => match key {
            b"tag_name" => Key::Tag,
            b"assets" => Key::Assets,
            _ => Key::None,
        },
        Asset if f.asset_depth == 1 => match key {
            b"name" => Key::Name,
            b"browser_download_url" => Key::Url,
            b"size" => Key::Size,
            _ => Key::None,
        },
        _ => return,
    };
}

#[no_mangle]
pub unsafe extern "C" fn xp_release_string(f: &mut Fields, p: *const u8, n: usize) {
    // SAFETY: JsonSax keeps the n-byte token buffer live during this callback.
    let s = unsafe { slice::from_raw_parts(p, n) };
    match mem::take(&mut f.key) {
        Key::Tag if f.position == Root && f.depth == 1 => {
            copy(&mut f.tag, s, true);
            f.tag_found = true;
        }
        Key::Name if f.position == Asset && f.asset_depth == 1 => copy(&mut f.name, s, true),
        Key::Url if f.position == Asset && f.asset_depth == 1 => copy(&mut f.candidate, s, false),
        _ => {}
    }
}
extern "C" {
    fn strtoul(s: *const c_char, end: *mut *mut c_char, base: i32) -> c_ulong;
}
fn size_value(token: &CStr) -> usize {
    // SAFETY: the SDK token is NUL-terminated. No end pointer is requested.
    unsafe { strtoul(token.as_ptr(), ptr::null_mut(), 10) as usize }
}

#[no_mangle]
pub unsafe extern "C" fn xp_release_number(f: &mut Fields, p: *const c_char, _len: usize) {
    if matches!(mem::take(&mut f.key), Key::Size) && f.position == Asset && f.asset_depth == 1 {
        // SAFETY: StreamingJsonParser::handleNumber appends NUL before calling.
        f.candidate_size = size_value(unsafe { CStr::from_ptr(p) });
    }
}
#[no_mangle]
pub extern "C" fn xp_release_scalar(f: &mut Fields) {
    f.key = Key::None;
}

#[no_mangle]
pub extern "C" fn xp_release_open(f: &mut Fields) {
    match f.position {
        Root => f.depth = f.depth.wrapping_add(1),
        Assets => {
            f.position = Asset;
            f.asset_depth = 1;
            f.name.fill(0);
            f.candidate[0] = 0;
            f.candidate_size = 0;
        }
        Asset => f.asset_depth = f.asset_depth.wrapping_add(1),
    }
    f.key = Key::None;
}
#[no_mangle]
pub extern "C" fn xp_release_close(f: &mut Fields) {
    match f.position {
        Root => f.depth = f.depth.saturating_sub(1),
        Asset => {
            f.asset_depth = f.asset_depth.wrapping_sub(1);
            if f.asset_depth == 0 {
                if f.wanted[0] != 0 && f.name == f.wanted {
                    f.url = f.candidate;
                    f.size = f.candidate_size;
                    f.firmware_found = true;
                }
                f.position = Assets;
            }
            f.key = Key::None;
        }
        Assets => {}
    }
}
#[no_mangle]
pub extern "C" fn xp_release_array(f: &mut Fields) {
    match f.position {
        Root if matches!(f.key, Key::Assets) && f.depth == 1 => f.position = Assets,
        Root => f.depth = f.depth.wrapping_add(1),
        Asset => f.asset_depth = f.asset_depth.wrapping_add(1),
        Assets => return,
    }
    f.key = Key::None;
}
#[no_mangle]
pub extern "C" fn xp_release_end_array(f: &mut Fields) {
    match f.position {
        Root => f.depth = f.depth.saturating_sub(1),
        Assets => f.position = Root,
        Asset => {
            f.asset_depth = f.asset_depth.wrapping_sub(1);
            f.key = Key::None;
        }
    }
}
