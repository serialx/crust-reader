//! Packet handling shared between the Embassy runner and host sockets.
#![forbid(unsafe_code)]

pub mod codec;
mod dhcp;
mod dns;
pub mod fetch;
pub mod nearby;

pub use dhcp::Leases;
pub use dns::{Destination, captive, mdns};

pub const HOTSPOT: &str = "CrossPoint-Reader";
pub const CHANNEL: u8 = 1;
pub const CLIENTS: u8 = 4;
pub const GATEWAY: [u8; 4] = [192, 168, 4, 1];
pub const MULTICAST: [u8; 4] = [224, 0, 0, 251];

struct Reply<'a> {
    data: &'a mut [u8],
    used: usize,
}

impl Reply<'_> {
    fn put(&mut self, bytes: &[u8]) -> Option<()> {
        let end = self.used.checked_add(bytes.len())?;
        self.data.get_mut(self.used..end)?.copy_from_slice(bytes);
        self.used = end;
        Some(())
    }

    fn word(&mut self, n: u16) -> Option<()> {
        self.put(&n.to_be_bytes())
    }

    fn number(&mut self, n: u32) -> Option<()> {
        self.put(&n.to_be_bytes())
    }
}

pub fn websocket_hash(key: &[u8], guid: &[u8]) -> [u8; 20] {
    use sha1::{Digest, Sha1};
    Sha1::new()
        .chain_update(key)
        .chain_update(guid)
        .finalize()
        .into()
}
