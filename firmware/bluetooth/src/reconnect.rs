//! The application selects one saved address. Never substitute another
//! remote during that visit, including after the six-attempt window.
use crate::{Address, Bonds, Peer};

#[derive(Default)]
pub struct Reconnect {
    selected: Option<Peer>,
    round_robin: usize,
    started: u32,
    last: u32,
    attempts: u8,
    paused: bool,
}

impl Reconnect {
    pub fn arm(&mut self, peer: Peer, now: u32) -> bool {
        if self.selected.is_some() {
            return false;
        }
        self.selected = Some(peer);
        self.paused = false;
        self.dropped(now);
        self.last = now.wrapping_sub(4000);
        true
    }
    pub fn cancel(&mut self, pause: bool, now: u32) {
        *self = Self {
            paused: pause,
            last: now,
            ..Self::default()
        };
    }
    pub fn forget(&mut self, addr: Address, now: u32) {
        if self.selected.is_some_and(|peer| peer.addr == addr) {
            self.cancel(false, now);
        }
    }
    pub fn dropped(&mut self, now: u32) {
        self.started = now;
        self.last = now;
        self.attempts = 0;
    }
    pub fn failed(&mut self, now: u32) {
        self.last = now;
    }

    pub fn due(&mut self, bonds: &Bonds, now: u32) -> Option<Peer> {
        if self.paused || now.wrapping_sub(self.last) < 4000 {
            return None;
        }
        let peer = if let Some(peer) = self.selected {
            if self.attempts >= 6 || now.wrapping_sub(self.started) >= 120000 {
                return None;
            }
            self.attempts += 1;
            bonds.find(peer.addr)?.peer
        } else {
            let entries = bonds.entries();
            if entries.is_empty() {
                return None;
            }
            self.round_robin %= entries.len();
            let peer = entries[self.round_robin].peer;
            self.round_robin += 1;
            peer
        };
        self.last = now;
        Some(peer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Bond;
    use trouble_host::prelude::*;

    #[test]
    fn never_fall_back_after_failure_forget_or_timeout() {
        let mut bonds = Bonds::default();
        for i in 1..=2 {
            let addr = Address::random([i; 6]);
            bonds.remember(Bond {
                peer: Peer {
                    addr,
                    name: [0; 32],
                },
                info: BondInformation::new(
                    addr.into(),
                    LongTermKey::new(8),
                    SecurityLevel::Encrypted,
                    true,
                ),
            });
        }
        let mut r = Reconnect::default();
        let peer = bonds.entries()[1].peer;
        let mut plan = Reconnect::default();
        assert!(plan.arm(peer, 0));
        plan.forget(bonds.entries()[0].peer.addr, 1);
        assert!(plan.due(&bonds, 2) == Some(peer));
        plan.forget(peer.addr, 3);
        assert!(plan.due(&bonds, 4002).is_none());
        assert!(plan.due(&bonds, 4003) == Some(bonds.entries()[0].peer));
        let now = u32::MAX - 10;
        assert!(r.arm(peer, now));
        assert!(!r.arm(bonds.entries()[0].peer, now));
        for n in 0..6 {
            let t = now.wrapping_add(n * 4100);
            assert!(r.due(&bonds, t) == Some(peer));
            r.failed(t.wrapping_add(100));
            assert!(r.due(&bonds, t.wrapping_add(4099)).is_none());
        }
        assert!(r.due(&bonds, 30000).is_none());
        r.dropped(31000);
        assert!(r.due(&bonds, 35000) == Some(peer));
        assert!(r.due(&bonds, 151000).is_none());
        r.dropped(151000);
        bonds.forget(peer.addr);
        assert!(r.due(&bonds, 155000).is_none());
        r.cancel(true, 155000);
        assert!(r.due(&bonds, 160000).is_none());
    }
}
