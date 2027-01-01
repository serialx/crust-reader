//! One versioned NVS blob. No native struct layout, pointers or old NimBLE keys.
use heapless::Vec;
use trouble_host::prelude::*;

use crate::Peer;

pub const LIMIT: usize = 4;
const RECORD: usize = 90;
pub type Image = [u8; 1 + LIMIT * RECORD];

#[derive(Clone, PartialEq)]
pub struct Bond {
    pub peer: Peer,
    pub info: BondInformation,
}

#[derive(Clone, Default, PartialEq)]
pub struct Bonds(Vec<Bond, LIMIT>);

impl Bonds {
    pub fn entries(&self) -> &[Bond] {
        &self.0
    }

    pub fn find(&self, addr: Address) -> Option<&Bond> {
        self.0
            .iter()
            .find(|b| b.peer.addr == addr || b.info.identity.match_address(&addr))
    }

    pub fn remember(&mut self, bond: Bond) -> bool {
        if !bond.info.is_bonded || !bond.info.security_level.encrypted() {
            return false;
        }
        if let Some(old) = self.0.iter_mut().find(|b| {
            b.peer.addr == bond.peer.addr || b.info.identity.match_identity(&bond.info.identity)
        }) {
            *old = bond;
            true
        } else {
            self.0.push(bond).is_ok()
        }
    }

    pub fn forget(&mut self, addr: Address) {
        self.0.retain(|b| b.peer.addr != addr);
    }

    pub fn encode(&self) -> Image {
        let mut bytes = [0; 1 + LIMIT * RECORD];
        bytes[0] = self.0.len() as u8;
        for (b, row) in self.0.iter().zip(bytes[1..].as_chunks_mut::<RECORD>().0) {
            row[..7].copy_from_slice(&b.peer.addr.to_bytes());
            row[7..39].copy_from_slice(&b.peer.name);
            let info = &b.info;
            row[39..46].copy_from_slice(&info.identity.addr.to_bytes());
            if let Some(irk) = info.identity.irk {
                row[46..62].copy_from_slice(&irk.to_le_bytes());
            }
            row[62..78].copy_from_slice(&info.ltk.to_le_bytes());
            row[78..80].copy_from_slice(&info.ediv.to_le_bytes());
            row[80..88].copy_from_slice(&info.rand);
            row[88] = info.encryption_key_len;
            row[89] = u8::from(info.security_level.authenticated());
        }
        bytes
    }

    pub fn decode(bytes: &Image) -> Option<Self> {
        fn address(bytes: &[u8]) -> Option<Address> {
            let kind = match bytes[0] {
                0 | 2 => AddrKind::PUBLIC,
                1 | 3 => AddrKind::RANDOM,
                _ => return None,
            };
            let mut addr: [u8; 6] = bytes[1..].try_into().ok()?;
            addr.reverse();
            Some(Address::new(kind, BdAddr::new(addr)))
        }
        let mut table = Self::default();
        for row in bytes[1..]
            .as_chunks::<RECORD>()
            .0
            .iter()
            .take(bytes[0] as usize)
        {
            if row[38] != 0 || !(7..=16).contains(&row[88]) {
                return None;
            }
            let peer = Peer {
                addr: address(&row[..7])?,
                name: row[7..39].try_into().ok()?,
            };
            let identity = Identity {
                addr: address(&row[39..46])?,
                irk: IdentityResolvingKey::from_le_bytes(row[46..62].try_into().ok()?),
            };
            let level = match row[89] {
                0 => SecurityLevel::Encrypted,
                1 => SecurityLevel::EncryptedAuthenticated,
                _ => return None,
            };
            let mut info = BondInformation::new(
                identity,
                LongTermKey::from_le_bytes(row[62..78].try_into().ok()?),
                level,
                true,
            );
            info.ediv = u16::from_le_bytes(row[78..80].try_into().ok()?);
            info.rand.copy_from_slice(&row[80..88]);
            info.encryption_key_len = row[88];
            table.remember(Bond { peer, info });
        }
        (table.0.len() == bytes[0] as usize).then_some(table)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn complete_keys_and_identity_round_trip_or_fail_closed() {
        let mut bonds = Bonds::default();
        for i in 1..=5 {
            let addr = Address::random([i; 6]);
            let mut info = BondInformation::new(
                Identity {
                    addr,
                    irk: IdentityResolvingKey::new(i as u128),
                },
                LongTermKey::new(42),
                SecurityLevel::Encrypted,
                true,
            );
            info.ediv = 13;
            info.rand = [4; 8];
            info.encryption_key_len = 12;
            assert_eq!(
                bonds.remember(Bond {
                    peer: Peer {
                        addr,
                        name: [0; 32]
                    },
                    info
                }),
                i <= 4
            );
        }
        let original = bonds.encode();
        assert!(Bonds::decode(&original) == Some(bonds.clone()));
        for (offset, value) in [(0, 5), (1, 255), (39, 1), (89, 6), (90, 3)] {
            let mut bad = original;
            bad[offset] = value;
            assert!(Bonds::decode(&bad).is_none());
        }
        bonds.forget(Address::random([1; 6]));
        assert!(bonds.find(Address::random([1; 6])).is_none());
        assert!(bonds.encode()[1 + 3 * RECORD..].iter().all(|b| *b == 0));
    }
}
