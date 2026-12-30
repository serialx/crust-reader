extern crate std;

use super::*;
use std::{collections::VecDeque, vec::Vec};

#[derive(Default)]
struct Radio {
    published: State,
    now: u32,
    answers: VecDeque<i32>,
    calls: Vec<(u32, u32)>,
    rows: u32,
    last_used: bool,
    attempted_row: bool,
}

impl EffectHost for Radio {
    fn call(&mut self, operation: Call, value: u32) -> u32 {
        self.calls.push((operation as u32, value));
        match operation {
            Call::Now => return self.now,
            Call::Delay => self.now = self.now.wrapping_add(value),
            Call::ScanComplete => return self.answers.pop_front().unwrap() as u32,
            Call::ClearScan => self.rows = 0,
            Call::ScanAppend | Call::HiddenAppend => self.rows += 1,
            Call::RowCount => return self.rows,
            Call::ScanFind => return u32::MAX,
            Call::LastCredential => return self.last_used.into(),
            Call::RowAttempted => return self.attempted_row.into(),
            Call::CopyAutoCredential if self.rows > 0 => self.attempted_row = true,
            Call::EntryReset => {
                self.rows = 0;
                self.attempted_row = false;
                return 1;
            }
            Call::ScanRead | Call::RowCredential => return 1,
            Call::RowFlags => return u32::from(value == 0 && self.rows > 1),
            _ => {}
        }
        0
    }

    fn publish(&mut self, state: &mut State) {
        self.published = *state;
    }
}

impl Radio {
    fn run(&mut self, event: u8, input: Input) {
        let mut state = self.published;
        state.run(self, event, 0, input);
    }

    fn enter(&mut self) {
        self.published.allow_auto = 1;
        self.run(0, Input::default());
    }

    fn poll(&mut self, elapsed: u32) {
        self.now = self.now.wrapping_add(elapsed);
        self.run(2, Input::default());
    }

    fn requests(&self) -> usize {
        self.calls
            .iter()
            .filter(|&&(op, _)| op == Call::ScanBegin as u32)
            .count()
    }

    fn retry(&mut self) {
        let start = self.calls.len();
        self.poll(500);
        assert_eq!(self.published.phase, Phase::Scanning as u8);
        assert_eq!(
            &self.calls[start..],
            &[
                (Call::ScanComplete as u32, 0),
                (Call::Now as u32, 0),
                (Call::Disconnect as u32, 0),
                (Call::Delay as u32, 100),
                (Call::Now as u32, 0),
                (Call::ScanBegin as u32, 0),
            ]
        );
    }

    fn hidden_only(&self) {
        assert_eq!(self.published.phase, Phase::List as u8);
        assert_eq!(self.published.automatic, 0);
        assert_eq!((self.published.count, self.published.real_count), (1, 0));
        assert_eq!(self.calls.last(), Some(&(Call::Paint as u32, 0)));
    }
}

#[test]
fn scan_connects_to_a_saved_result_after_zero_to_three_refusals() {
    for refused in 0..=3 {
        let mut radio = Radio::default();
        radio.answers.extend(core::iter::repeat_n(-2, refused));
        radio.answers.push_back(1);
        radio.enter();
        for _ in 0..refused {
            radio.retry();
        }
        radio.poll(0);
        assert_eq!(radio.requests(), refused + 1);
        assert_eq!(radio.published.phase, Phase::AutoConnecting as u8);
        assert_eq!(radio.published.automatic, 1);
        assert!(radio.calls.contains(&(Call::ConnectionStart as u32, 0)));
    }
}

#[test]
fn repeated_refusal_ends_on_the_hidden_row_and_rescan_has_three_retries() {
    let mut radio = Radio::default();
    radio.answers.extend([-2; 8]);
    radio.enter();
    for scan in 1..=2 {
        if scan == 2 {
            radio.run(
                2,
                Input {
                    pressed: model::RIGHT,
                    ..Input::default()
                },
            );
        }
        for _ in 0..3 {
            radio.retry();
        }
        radio.poll(0);
        radio.hidden_only();
        assert_eq!(radio.requests(), scan * 4);
        assert!(radio.now < 3000 * scan as u32);
    }
}

#[test]
fn refused_scan_waits_until_500_ms_even_across_clock_wrap() {
    for now in [0, u32::MAX - 200] {
        let mut radio = Radio {
            now,
            answers: [-2, -2].into(),
            ..Radio::default()
        };
        radio.enter();
        let start = radio.calls.len();
        radio.poll(499);
        assert_eq!(radio.published.phase, Phase::Scanning as u8);
        assert_eq!(
            &radio.calls[start..],
            &[(Call::ScanComplete as u32, 0), (Call::Now as u32, 0)]
        );
        radio.poll(1);
        assert_eq!(radio.requests(), 2);
    }
}

#[test]
fn scan_failure_at_or_after_five_seconds_is_final() {
    for elapsed in [5000, 60001] {
        let mut radio = Radio::default();
        radio.answers.push_back(-2);
        radio.enter();
        radio.poll(elapsed);
        radio.hidden_only();
        assert_eq!(radio.requests(), 1);
    }
}

#[test]
fn first_saved_network_gets_fifteen_seconds_each_visit_and_second_gets_seven() {
    let mut radio = Radio {
        last_used: true,
        ..Radio::default()
    };
    for _ in 0..2 {
        radio.enter();
        radio.poll(7001);
        assert_eq!(radio.published.phase, Phase::AutoConnecting as u8);
        radio.poll(7999);
        assert_eq!(radio.published.phase, Phase::AutoConnecting as u8);
        radio.poll(1);
        assert_eq!(radio.published.phase, Phase::Scanning as u8);

        radio.answers.push_back(1);
        radio.poll(0);
        assert_eq!(radio.published.phase, Phase::AutoConnecting as u8);
        radio.poll(7000);
        assert_eq!(radio.published.phase, Phase::AutoConnecting as u8);
        radio.poll(1);
        assert_eq!(radio.published.phase, Phase::List as u8);

        radio.run(
            2,
            Input {
                released: model::CONFIRM,
                ..Input::default()
            },
        );
        radio.poll(15000);
        assert_eq!(radio.published.phase, Phase::Connecting as u8);
        radio.poll(1);
        assert_eq!(radio.published.phase, Phase::Failed as u8);
    }
}
