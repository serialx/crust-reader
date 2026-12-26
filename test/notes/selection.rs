#![forbid(unsafe_code)]
#[path = "../../rust/crates/xp-ffi/src/app/epub/children/selection_render/policy.rs"]
mod policy;
fn main() {
    for i in 0..32 {
        let (x, y, held, tap, pressed) = policy::touch(
            i & 8 != 0,
            i & 16 != 0,
            |x, y| {
                *x = -1;
                *y = 1;
                i & 1 != 0
            },
            |x, y| {
                *x = 2;
                *y = 3;
                i & 2 != 0
            },
            |x, y| {
                *x += 2;
                *y += 3;
                i & 4 != 0
            },
        );
        println!("{x} {y} {} {} {}", held as u8, tap as u8, pressed as u8);
    }
    for count in 0..=65535 {
        for i in 0..4 {
            print!(
                "{}",
                policy::low_memory(5120 + 2 * count + (i & 1), 4096 + (i >> 1), count) as u8
            );
        }
    }
}
