// SAFETY(unsafe_code): The test installs matching callbacks that only count calls and read borrowed text during the call.
// The staticlib has no Rust test harness. Exercise its real leaf with just the
// two callbacks it uses. Run with XP_LOG_LEVEL=off, 0, 1 and 2.
mod app {
    pub mod epub {
        pub mod app_abi {
            pub struct Text<'a>(pub &'a [u8]);
            impl<'a> Text<'a> {
                pub fn from_bytes(bytes: &'a [u8]) -> Self {
                    Self(bytes)
                }
            }
        }
        pub mod abi {
            use super::app_abi::Text;
            pub struct XpEpubLeaves {
                pub log_enabled: unsafe fn(u8) -> u8,
                pub log: unsafe fn(u8, Text, Text),
            }
        }
        mod logging {
            include!("../src/app/epub/logging.rs");
        }
        mod book_owner {
            use super::{abi::XpEpubLeaves, app_abi};
            pub(super) mod log {
                include!("../src/app/epub/book_owner/log.rs");
            }
        }

        #[test]
        fn disabled_lines_neither_query_nor_format() {
            use core::fmt;
            use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
            static QUERIES: AtomicUsize = AtomicUsize::new(0);
            static FORMATS: AtomicUsize = AtomicUsize::new(0);
            static LINES: AtomicUsize = AtomicUsize::new(0);
            struct Probe;
            impl fmt::Display for Probe {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    FORMATS.fetch_add(1, Relaxed);
                    f.write_str("probe")
                }
            }
            let mut leaves = abi::XpEpubLeaves {
                log_enabled: |_| {
                    QUERIES.fetch_add(1, Relaxed);
                    1
                },
                log: |severity, origin, message| {
                    assert_eq!(origin.0, b"TAG");
                    assert_eq!(message.0, b"probe");
                    LINES.fetch_add(1 << severity, Relaxed);
                },
            };
            let expected = match option_env!("XP_LOG_LEVEL") {
                Some("off") => 0,
                Some("0") => 0b010,
                Some("1") => 0b110,
                Some("2") | None => 0b111,
                _ => unreachable!(),
            };
            for severity in 0..3 {
                let enabled = (expected >> severity) & 1;
                assert_eq!(unsafe { leaves.log_on(severity) }, enabled as u8);
                book_owner::log::message(&leaves, severity, b"TAG", format_args!("{Probe}"));
                assert_eq!(QUERIES.swap(0, Relaxed), 2 * enabled);
                assert_eq!(FORMATS.swap(0, Relaxed), enabled);
                unsafe {
                    leaves.log_line(severity, app_abi::Text(b"TAG"), app_abi::Text(b"probe"));
                }
                assert_eq!(LINES.swap(0, Relaxed), (2 * enabled) << severity);
            }
            leaves.log_enabled = |_| 0;
            book_owner::log::with_tail(&leaves, 1, b"TAG", format_args!("{Probe}"), &[]);
            assert_eq!(FORMATS.load(Relaxed), 0);
        }
    }
}
