// SAFETY(unsafe_code): These test leaves sample the current synthetic display and settings.
include!("loans.rs");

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
