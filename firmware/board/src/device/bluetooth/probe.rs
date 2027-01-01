//! Device check. No guest, no storage and no possible Connect command.
//! Count distinct addresses only for the duration of a scan. Never log them.
use super::*;
use core::cell::{Cell, RefCell};
use embassy_time::Timer;
use esp_hal::efuse::{InterfaceMacAddress, interface_mac_address};
use esp_println::println;

struct Probe {
    stack_free: Cell<usize>,
    seen: RefCell<[Option<Address>; 256]>,
    started: Cell<bool>,
    finished: Cell<bool>,
}

impl Probe {
    // Sample the executor frame at the callbacks. This is an upper bound
    // on the minimum remaining stack, not a fill-pattern watermark.
    #[inline(never)]
    fn sample_stack(&self) {
        unsafe extern "C" {
            static _stack_end: u8;
        }
        let local = 0u8;
        let position = core::hint::black_box(&raw const local).addr();
        let free = position.saturating_sub((&raw const _stack_end).addr());
        self.stack_free.set(self.stack_free.get().min(free));
    }
}

impl Port for Probe {
    fn ready(&self, address: Address) {
        self.sample_stack();
        let expected = interface_mac_address(InterfaceMacAddress::Bluetooth);
        println!(
            "BLE address_match={}",
            &address.to_bytes()[1..] == expected.as_bytes()
        );
        super::super::heap::log();
    }
    async fn next(&self) -> Command {
        if !self.started.replace(true) {
            return Command::Scan(5000);
        }
        // The host waits for a cancellation command during the scan.
        if !self.finished.get() {
            core::future::pending::<()>().await;
        }
        Command::Stop
    }
    fn advertisement(&self, addr: Address, _: i8, _: &[u8]) {
        self.sample_stack();
        let mut seen = self.seen.borrow_mut();
        for slot in seen.iter_mut() {
            if *slot == Some(addr) {
                break;
            }
            if slot.is_none() {
                *slot = Some(addr);
                break;
            }
        }
    }
    fn scan_finished(&self) {
        let count = self.seen.borrow().iter().flatten().count();
        println!("BLE advertisers={}", count);
        println!("BLE sampled_stack_free={}", self.stack_free.get());
        super::super::heap::log();
        self.finished.set(true);
    }
    fn saved(&self, _: Address) -> Option<BondInformation> {
        None
    }
    fn save(&self, _: Bond) -> bool {
        false
    }
    fn linked(&self, _: Peer, _: Layout) {
        unreachable!()
    }
    fn report(&self, _: u8, _: &[u8]) {
        unreachable!()
    }
    fn down(&self, _: Option<Failure>) {
        unreachable!()
    }
}

#[embassy_executor::task]
pub async fn scan() {
    Timer::after_secs(4).await;
    for _ in 0..2 {
        println!("BLE off");
        super::super::heap::log();
        let probe = Probe {
            stack_free: Cell::new(usize::MAX),
            seen: RefCell::new([None; 256]),
            started: Cell::new(false),
            finished: Cell::new(false),
        };
        let result = session(&probe).await;
        Timer::after_millis(500).await;
        println!("BLE released {:?}", result);
        super::super::heap::log();
        if result.is_err() {
            return;
        }
    }
    println!("BLE done");
}
