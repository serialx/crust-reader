// SAFETY(unsafe_code): The local C++ driver calls the supplied functions synchronously and retains nothing.
// The executable owns both halves and calls the script once. The C++ fixture
// passes initialized output references for the duration of each probe only.
extern crate self as xp_ui;
mod buttons;
mod model;

extern "C" fn sample(home: u8, input: &mut model::Input) {
    buttons::sample(home, input)
}
extern "C" fn consume() -> bool {
    buttons::consume()
}
extern "C" fn finish() {
    buttons::finish()
}
extern "C" fn reader(mask: u32, kind: u8, home: u8) -> u8 {
    buttons::reader(mask, kind, 1000, home)
}
unsafe extern "C" {
    safe fn compare(
        read: extern "C" fn(u8, &mut model::Input),
        release: extern "C" fn() -> bool,
        end: extern "C" fn(),
        query: extern "C" fn(u32, u8, u8) -> u8,
    );
}
fn main() {
    compare(sample, consume, finish, reader);
}
