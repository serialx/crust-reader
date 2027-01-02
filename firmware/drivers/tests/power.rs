use crust_drivers::{capacity::Capacity, sensors::Sensors};
use embassy_futures::block_on;
use embedded_hal_async::{
    delay::DelayNs,
    i2c::{ErrorKind, ErrorType, I2c, Operation},
};

#[derive(Default)]
struct Clock(Vec<u32>);
impl DelayNs for Clock {
    async fn delay_ns(&mut self, n: u32) {
        self.0.push(n)
    }
}

#[derive(Default)]
struct Gauge {
    design: u16,
    full: u16,
    status: u16,
    current: i16,
    soc: u16,
    cursor: u16,
    stuck: bool,
    fail: Option<u8>,
    writes: Vec<(u8, u16)>,
}
impl ErrorType for Gauge {
    type Error = ErrorKind;
}
impl I2c for Gauge {
    async fn transaction(&mut self, addr: u8, ops: &mut [Operation<'_>]) -> Result<(), ErrorKind> {
        assert_eq!(addr, 0x55);
        match ops {
            [Operation::Write([reg]), Operation::Read(buf)] if self.fail != Some(*reg) => {
                let val = match reg {
                    0x0c => self.current as u16,
                    0x12 => self.full,
                    0x2c => self.soc,
                    0x3a => self.status,
                    0x3c => self.design,
                    0x40 => match self.cursor {
                        0x929d => self.full.swap_bytes(),
                        0x929f => self.design.swap_bytes(),
                        _ => panic!("wrong block"),
                    },
                    0x60 => {
                        self.cursor = 0;
                        0x2481
                    }
                    _ => return Err(ErrorKind::Other),
                };
                buf.copy_from_slice(&val.to_le_bytes());
            }
            [Operation::Write([reg, lo, hi])] if self.fail != Some(*reg) => {
                let val = u16::from_le_bytes([*lo, *hi]);
                self.writes.push((*reg, val));
                match (*reg, val) {
                    (0x3e, v) => self.cursor = v,
                    (0, 0x90) if !self.stuck => self.status |= 0x400,
                    (0, 0x91 | 0x92) => self.status &= !0x400,
                    (0x40, _) => assert_ne!(self.cursor, 0),
                    _ => {}
                }
            }
            _ => return Err(ErrorKind::Other),
        }
        Ok(())
    }
}

#[test]
fn signed_current_percentage_and_failed_reads() {
    block_on(async {
        let mut s = Sensors(Gauge::default());
        for v in [i16::MIN, -1, 0, 1, 256, i16::MAX] {
            s.0.current = v;
            assert_eq!(s.charging().await, v > 0);
        }
        for v in [0, 1, 19, 20, 100, 101, u16::MAX] {
            s.0.soc = v;
            assert_eq!(s.percent().await, Some(v.min(100)));
        }
        s.0.fail = Some(0x0c);
        assert!(!s.charging().await);
        s.0.fail = Some(0x2c);
        assert_eq!(s.percent().await, None);
    })
}

fn steps(chip: Gauge) -> (Gauge, Vec<u32>) {
    block_on(async {
        let mut bus = Sensors(chip);
        let mut state = Capacity::default();
        let mut clock = Clock::default();
        let mut times = Vec::new();
        let mut prev = 0;
        for t in (0u32..=18000).step_by(100) {
            let pending = state.poll(&mut bus, &mut clock, t.wrapping_sub(2000)).await;
            if bus.0.writes.len() != prev {
                times.push(t);
                prev = bus.0.writes.len();
            }
            if !pending {
                assert!(!state.poll(&mut bus, &mut clock, t).await);
                assert_eq!(clock.0.iter().filter(|&&n| n == 66000).count(), prev);
                return (bus.0, times);
            }
        }
        panic!("capacity load did not stop")
    })
}

#[test]
fn scheduled_capacity_load_and_no_change_cases() {
    let (chip, times) = steps(Gauge {
        design: 3000,
        full: 3000,
        status: 6,
        ..Default::default()
    });
    assert_eq!(times, [0, 1500, 3000, 4500, 6000, 6500, 7000, 7500]);
    let mut expected = vec![
        (0, 0x0414),
        (0, 0x3672),
        (0, 0xffff),
        (0, 0xffff),
        (0, 0x90),
    ];
    for addr in [0x929d, 0x929f] {
        expected.extend([(0x3e, addr), (0x3e, addr), (0x40, 0x8a02), (0x60, 0x24b8)]);
    }
    expected.extend([(0, 0x91), (0, 0x30)]);
    assert_eq!(chip.writes, expected);
    for (design, full) in [(650, 812), (500, 3000), (0, 0)] {
        assert!(
            steps(Gauge {
                design,
                full,
                status: 6,
                ..Default::default()
            })
            .0
            .writes
            .is_empty()
        );
    }
    let (chip, _) = steps(Gauge {
        design: 650,
        full: 813,
        status: 6,
        ..Default::default()
    });
    assert_eq!(
        chip.writes.iter().filter(|&&(reg, _)| reg == 0x40).count(),
        1
    );
}

#[test]
fn failure_timeout_and_interrupted_load_exit_and_seal() {
    for reg in [0x3c, 0x3a, 0x40, 0x60] {
        let (chip, _) = steps(Gauge {
            design: 3000,
            full: 3000,
            status: 6,
            fail: Some(reg),
            ..Default::default()
        });
        if reg == 0x3c || reg == 0x3a {
            assert!(chip.writes.is_empty());
        } else {
            assert!(chip.writes.ends_with(&[(0, 0x92), (0, 0x30)]));
        }
    }
    let (chip, times) = steps(Gauge {
        design: 3000,
        status: 2,
        stuck: true,
        ..Default::default()
    });
    assert_eq!(times, [0, 5000, 5500]);
    assert_eq!(chip.writes, [(0, 0x90), (0, 0x92), (0, 0x30)]);
    assert_eq!(
        steps(Gauge {
            design: 650,
            status: 0x400,
            ..Default::default()
        })
        .0
        .writes,
        [(0, 0x91), (0, 0x30)]
    );
}

#[cfg(feature = "preview")]
#[test]
fn preview_wake_checks_the_physical_button_and_usb_boot_exceptions() {
    use crust_drivers::power::{Boot, PreviewWake::*, Start, Wake};
    // HalGPIO.cpp:364-373 and main.cpp:1015-1046.
    let mut boot = Boot {
        cause: Wake::Usb,
        verified: false,
        keys: Default::default(),
    };
    for mode in [Drive, ManagedButton, Picco { plugged: true }] {
        assert_eq!(boot.preview_start(mode, false, false), Start::Splash);
    }
    assert_eq!(boot.preview_start(SerialOnly, true, true), Start::Park);
    boot.cause = Wake::Power;
    for mode in [Drive, SerialOnly, Picco { plugged: false }] {
        assert_eq!(boot.preview_start(mode, false, true), Start::Park);
        assert_eq!(boot.preview_start(mode, true, false), Start::Retain);
    }
    for mode in [ManagedButton, Picco { plugged: true }] {
        assert_eq!(boot.preview_start(mode, false, false), Start::Retain);
        assert_eq!(boot.preview_start(mode, false, true), Start::Splash);
    }
}
