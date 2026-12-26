//! Compare every event and every token allocation with the original push reader.
#![allow(dead_code)]
#![forbid(unsafe_code)]
use std::{
    collections::TryReserveError,
    io::{self, BufRead},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    vec::Vec as List,
};
use xp_core::{
    json::{self, reader::Kind},
    opds::Error,
};
#[path = "../../rust/crates/xp-core/src/opds/json/sax.rs"]
mod current;
#[path = "legacy/sax.rs"]
mod original;

// Both readers import the token Vec from their parent. Measure capacity
// growth on the real Vec, excluding allocations used to record the events.
static LARGEST: AtomicUsize = AtomicUsize::new(0);
static COUNT: AtomicUsize = AtomicUsize::new(0);
#[derive(Default)]
#[repr(transparent)]
struct Vec<T>(List<T>);
impl<T> Vec<T> {
    fn new() -> Self {
        Self(List::new())
    }
    fn try_reserve(&mut self, n: usize) -> Result<(), TryReserveError> {
        let old = self.0.capacity();
        self.0.try_reserve(n)?;
        if self.0.capacity() != old {
            LARGEST.fetch_max(self.0.capacity() * size_of::<T>(), Relaxed);
            COUNT.fetch_add(1, Relaxed);
        }
        Ok(())
    }
}
impl<T> std::ops::Deref for Vec<T> {
    type Target = List<T>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl<T> std::ops::DerefMut for Vec<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
#[derive(Debug, PartialEq, Eq)]
enum Event {
    Open(bool),
    Close(bool),
    Token(Kind, List<u8>),
}
struct Trace(List<Event>);
macro_rules! probe {
    ($reader:ident, $run:ident) => {
        impl $reader::Events for Trace {
            fn open(&mut self, object: bool) {
                self.0.push(Event::Open(object));
            }
            fn close(&mut self, object: bool) -> Result<(), Error> {
                self.0.push(Event::Close(object));
                Ok(())
            }
            fn token(&mut self, kind: Kind, bytes: &[u8]) -> Result<(), Error> {
                self.0.push(Event::Token(kind, bytes.to_vec()));
                Ok(())
            }
        }
        fn $run(input: &[u8], chunk: usize) -> (List<Event>, Result<(), Error>, usize, usize) {
            COUNT.store(0, Relaxed);
            LARGEST.store(0, Relaxed);
            let mut trace = Trace(List::new());
            let mut parser = $reader::Sax::default();
            let result = input
                .chunks(chunk)
                .try_for_each(|b| parser.write(b, &mut trace))
                .and_then(|_| parser.finish());
            (trace.0, result, COUNT.load(Relaxed), LARGEST.load(Relaxed))
        }
    };
}
probe!(original, before);
probe!(current, after);

fn main() {
    assert!(size_of::<current::Sax>() <= size_of::<original::Sax>());
    let mut count = 0;
    let mut largest = 0;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let hex = line.split(' ').nth(4).unwrap();
        let input: List<_> = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect();
        for chunk in [1, 7, 31, 1024, 2048, usize::MAX] {
            let expected = before(&input, chunk);
            let actual = after(&input, chunk);
            assert_eq!(expected, actual);
            largest = largest.max(actual.3);
            count += 1;
        }
    }
    assert!(count > 0);
    println!(
        "{count} schedules, parser bytes {} -> {}, largest token request {largest}",
        size_of::<original::Sax>(),
        size_of::<current::Sax>()
    );
}
