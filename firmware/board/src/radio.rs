//! Wi-Fi ownership is exclusive, even on boards that can time-share the PHY.
//! The BLE task waits for a demand change alongside its input future, stops
//! its controller and releases RADIO.bluetooth() while Wi-Fi is wanted.
use core::sync::atomic::{AtomicBool, Ordering};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};

pub struct Demand {
    requested: AtomicBool,
    changed: Signal<CriticalSectionRawMutex, ()>,
}

impl Demand {
    pub const fn new() -> Self {
        Self {
            requested: AtomicBool::new(false),
            changed: Signal::new(),
        }
    }

    pub fn set(&self, wanted: bool) {
        if self.requested() != wanted {
            self.requested.store(wanted, Ordering::Release);
            self.changed.signal(());
        }
    }

    pub fn requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    /// One listener. Recheck the level even after a cancelled wait.
    pub async fn wait_for(&self, wanted: bool) {
        while self.requested() != wanted {
            self.changed.wait().await;
        }
    }
}

impl Default for Demand {
    fn default() -> Self {
        Self::new()
    }
}

pub static WIFI_DEMAND: Demand = Demand::new();

/// Values consumed by xp-ui's connection state machine.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i32)]
pub enum Link {
    Starting = 0,
    Missing = 1,
    Online = 3,
    Failed = 4,
    Disconnected = 6,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Station,
    AccessPoint,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Network {
    pub mode: Option<Mode>,
    pub link: Link,
    pub address: [u8; 4],
}

impl Network {
    pub const OFF: Self = Self {
        mode: None,
        link: Link::Disconnected,
        address: [0; 4],
    };

    pub fn status(&self) -> Link {
        match self.link {
            Link::Online if self.address == [0; 4] => Link::Starting,
            // Arduino retries a missing AP. The UI observes a disconnected
            // station and lets its manual or saved-join timeout expire.
            Link::Missing if self.mode == Some(Mode::Station) => Link::Disconnected,
            other => other,
        }
    }

    pub fn address(&self, ap: bool) -> u32 {
        if self.mode == Some(if ap { Mode::AccessPoint } else { Mode::Station }) {
            u32::from_le_bytes(self.address)
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_station_waits_for_the_application_timeout() {
        let mut state = Network {
            mode: Some(Mode::Station),
            link: Link::Missing,
            ..Network::OFF
        };
        assert_eq!(state.status(), Link::Disconnected);
        assert_eq!(state.link, Link::Missing);
        state.link = Link::Failed;
        assert_eq!(state.status(), Link::Failed);
    }

    #[test]
    fn association_needs_a_lease_and_is_not_an_access_point() {
        let mut state = Network {
            mode: Some(Mode::Station),
            link: Link::Online,
            ..Network::OFF
        };
        assert_eq!(state.status(), Link::Starting);
        state.address = [3, 2, 1, 4];
        assert_eq!(state.status(), Link::Online);
        assert_eq!(state.address(false), 0x04010203);
        assert_eq!(state.address(true), 0);
        state.link = Link::Failed;
        assert_eq!(state.status(), Link::Failed);
        assert_eq!(Network::OFF.status(), Link::Disconnected);
    }
}
