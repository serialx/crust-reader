// SAFETY(unsafe_code): These test leaves sample the current synthetic display and settings.
include!("loans.rs");

#[repr(C)]
struct ScreenSize {
    width: i32,
    height: i32,
}
unsafe extern "C" {
    safe fn geometry() -> ScreenSize;
    safe fn mode() -> u8;
    safe fn crop() -> u8;
    safe fn set_mode(value: u8);
}

#[allow(non_camel_case_types)]
enum Field {
    sleepScreen,
    sleepScreenCoverMode,
}
use Field as at;
struct RecordView;
fn record() -> RecordView {
    RecordView
}
impl RecordView {
    fn get(&self, field: Field) -> u8 {
        match field {
            Field::sleepScreen => mode(),
            Field::sleepScreenCoverMode => crop(),
        }
    }
    fn set(&self, field: Field, value: u8) {
        assert!(matches!(field, Field::sleepScreen));
        set_mode(value);
    }
}
