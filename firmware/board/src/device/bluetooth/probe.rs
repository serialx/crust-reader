//! Device check. No guest, no storage and no possible Connect command.
//! Count distinct addresses only for the duration of a scan. Never log them.
use super::*;
use core::cell::Cell;
use embassy_time::Timer;
use esp_hal::efuse::{InterfaceMacAddress, interface_mac_address};
use esp_println::println;

struct Probe {
    seen: RefCell<[Option<Address>; 256]>,
    started: Cell<bool>,
    finished: Cell<bool>,
}

impl Port for Probe {
    fn ready(&self, address: Address) {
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
