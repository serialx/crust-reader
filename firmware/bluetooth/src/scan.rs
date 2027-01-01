use heapless::Vec;
use trouble_host::prelude::*;

#[derive(Default, Clone, Copy, PartialEq)]
pub struct Peer {
    pub addr: Address,
    pub name: [u8; 32],
}

impl Peer {
    // NimBLEAddress::toString defaults to lower case, in display order.
    pub fn address(&self) -> [u8; 18] {
        let mut out = [0; 18];
        let digits = b"0123456789abcdef";
        for (i, &b) in self.addr.to_bytes()[1..].iter().enumerate() {
            out[i * 3] = digits[(b >> 4) as usize];
            out[i * 3 + 1] = digits[(b & 15) as usize];
            if i != 5 {
                out[i * 3 + 2] = b':';
            }
        }
        out
    }
    pub fn matches(&self, addr: &[u8]) -> bool {
        self.address()[..17].eq_ignore_ascii_case(addr)
    }
}

#[derive(Default)]
pub struct Scan {
    results: Vec<(Peer, i8), 24>,
}

impl Scan {
    pub fn peers(&self) -> impl ExactSizeIterator<Item = Peer> + '_ {
        self.results.iter().map(|(p, _)| *p)
    }

    pub fn observe(&mut self, addr: Address, rssi: i8, mut data: &[u8]) {
        let mut name = &[][..];
        let mut hid = false;
        while let Some((&n, rest)) = data.split_first() {
            let Some((field, tail)) = rest.split_at_checked(n as usize) else {
                break;
            };
            let Some((&kind, value)) = field.split_first() else {
                break;
            };
            match kind {
                2 | 3 => hid |= value.chunks_exact(2).any(|uuid| uuid == [0x12, 0x18]),
                0x19 => hid |= value == [0xc1, 3],
                8 if name.is_empty() => name = value,
                9 => name = value,
                _ => {}
            }
            data = tail;
        }
        let n = name
            .iter()
            .position(|b| *b == 0)
            .unwrap_or(name.len())
            .min(31);
        if n == 0 && !hid {
            return;
        }
        let mut peer = Peer {
            addr,
            ..Peer::default()
        };
        if n == 0 {
            let label = peer.address();
            peer.name[..18].copy_from_slice(&label);
        } else {
            peer.name[..n].copy_from_slice(&name[..n]);
        }
        if let Some((old, level)) = self.results.iter_mut().find(|(p, _)| p.addr == addr) {
            *level = rssi;
            if n > 0 {
                old.name = peer.name;
            }
        } else if self.results.is_full() {
            if let Some(weak) = self.results.iter_mut().min_by_key(|(_, level)| *level)
                && weak.1 < rssi
            {
                *weak = (peer, rssi);
            }
        } else {
            let _ = self.results.push((peer, rssi));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scan_responses_and_rssi_eviction() {
        let mut scan = Scan::default();
        let addr = Address::random([0xab, 1, 2, 3, 4, 5]);
        scan.observe(addr, -30, &[6, 9, 0]);
        assert_eq!(scan.peers().len(), 0);
        scan.observe(addr, -30, &[3, 3, 0x12, 0x18]);
        assert!(scan.peers().next().unwrap().matches(b"05:04:03:02:01:ab"));
        scan.observe(addr, -31, &[3, 9, b'K', b'B']);
        scan.observe(addr, -32, &[3, 0x19, 0xc1, 3]);
        assert_eq!(&scan.peers().next().unwrap().name[..3], b"KB\0");
        for n in 0..25 {
            scan.observe(Address::random([n; 6]), -80 + n as i8, &[2, 8, 65]);
        }
        assert_eq!(scan.peers().len(), 24);
        assert!(scan.peers().all(|p| p.addr != Address::random([0; 6])));
    }
}
