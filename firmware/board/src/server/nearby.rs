//! Packet format of the SDK's NearbyTransfer. The product does not currently
//! launch an ESP-NOW activity. Keep this transport separate from the HTTP
//! relay and never change a connected station into a peer behind its owner.
use core::future::Future;

pub const LIMIT: usize = 1100;
const HEADER: usize = 16;
const PREFIX: &[u8; 5] = b"CIFT\x01";
pub type Address = [u8; 6];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Discover = 1,
    Advertise,
    Offer,
    Accept,
    Reject,
    Data,
    Ack,
    Complete,
    Result,
    Cancel,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Packet<'a> {
    pub kind: Kind,
    pub session: u32,
    pub sequence: u32,
    pub body: &'a [u8],
}

impl<'a> Packet<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        use Kind::*;
        let kinds = [
            Discover, Advertise, Offer, Accept, Reject, Data, Ack, Complete, Result, Cancel,
        ];
        let body = bytes.get(HEADER..)?;
        if bytes.len() > LIMIT
            || !bytes.starts_with(PREFIX)
            || body.len() != usize::from(u16::from_le_bytes([bytes[6], bytes[7]]))
        {
            return None;
        }
        Some(Self {
            kind: *kinds.get(usize::from(bytes[5].checked_sub(1)?))?,
            session: u32::from_le_bytes(bytes[8..12].try_into().ok()?),
            sequence: u32::from_le_bytes(bytes[12..16].try_into().ok()?),
            body,
        })
    }

    pub fn write<'b>(&self, out: &'b mut [u8]) -> Option<&'b [u8]> {
        if self.body.len() > LIMIT - HEADER {
            return None;
        }
        let out = out.get_mut(..HEADER + self.body.len())?;
        out[..5].copy_from_slice(PREFIX);
        out[5] = self.kind as u8;
        out[6..8].copy_from_slice(&(self.body.len() as u16).to_le_bytes());
        out[8..12].copy_from_slice(&self.session.to_le_bytes());
        out[12..16].copy_from_slice(&self.sequence.to_le_bytes());
        out[HEADER..].copy_from_slice(self.body);
        Some(out)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Sender,
    Receiver,
}

/// Advance the CRC and the sequence exactly once, after accepting data
/// or the corresponding acknowledgement. Duplicates can be acknowledged
/// again without appending their bytes to the file.
pub struct Progress {
    role: Role,
    id: u32,
    next: u32,
    remaining: u64,
    chunk: u16,
    crc: u32,
}

impl Progress {
    pub fn new(role: Role, id: u32, total: u64, chunk: u16) -> Self {
        Self {
            role,
            id,
            next: 0,
            remaining: total,
            chunk: chunk.clamp(224, 1024),
            crc: !0,
        }
    }
    pub fn chunk(&self) -> usize {
        self.remaining.min(u64::from(self.chunk)) as usize
    }
    pub fn next_sequence(&self) -> u32 {
        self.next
    }
    pub fn crc32(&self) -> u32 {
        !self.crc
    }
    pub fn receive(&mut self, data: &Packet<'_>) -> bool {
        self.role == Role::Receiver
            && data.kind == Kind::Data
            && self.id == data.session
            && data.sequence == self.next
            && self.advance(data.body)
    }
    pub fn acknowledge(&mut self, ack: &Packet<'_>, sent: &[u8]) -> bool {
        self.role == Role::Sender
            && ack.kind == Kind::Ack
            && self.id == ack.session
            && ack.sequence == self.next.wrapping_add(1)
            && self.advance(sent)
    }
    fn advance(&mut self, bytes: &[u8]) -> bool {
        let Some(left) = self.remaining.checked_sub(bytes.len() as u64) else {
            return false;
        };
        self.remaining = left;
        self.next = self.next.wrapping_add(1);
        for b in bytes {
            self.crc ^= u32::from(*b);
            for _ in 0..8 {
                self.crc = (self.crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(self.crc & 1));
            }
        }
        true
    }
}

/// One exclusive radio loan. Send futures must run to completion before
/// reusing the station. A receiver lends packet data only through the visitor.
pub trait Link {
    type Error;
    fn send(&mut self, to: Address, data: &[u8]) -> impl Future<Output = Result<(), Self::Error>>;
    fn poll(&mut self, visit: impl FnOnce(Address, Packet<'_>)) -> bool;
}

#[cfg(all(target_os = "none", feature = "nearby"))]
pub mod station {
    use super::{Address, LIMIT, Link, Packet};
    use esp_radio::{
        esp_now::{EspNow, EspNowError, EspNowWifiInterface, PeerInfo},
        wifi::{PowerSaveMode, WifiController, WifiError},
    };

    #[derive(Debug)]
    pub enum Error {
        Connected,
        Length,
        Wifi(WifiError),
        Radio(EspNowError),
    }

    pub struct Station<'a, 'd> {
        radio: EspNow,
        channel: u8,
        _owner: &'a mut WifiController<'d>,
    }

    impl<'a, 'd> Station<'a, 'd> {
        /// The radio owner supplies an unassociated station, before starting
        /// DHCP. Drop the link before returning the controller to its owner.
        pub fn begin(owner: &'a mut WifiController<'d>, channel: u8) -> Result<Self, Error> {
            if owner.is_connected() {
                return Err(Error::Connected);
            }
            owner
                .set_power_saving(PowerSaveMode::None)
                .map_err(Error::Wifi)?;
            let radio = owner.esp_now();
            radio.set_channel(channel).map_err(Error::Radio)?;
            Ok(Self {
                radio,
                channel,
                _owner: owner,
            })
        }
        pub fn address(&self) -> Address {
            esp_hal::efuse::base_mac_address()
                .as_bytes()
                .try_into()
                .expect("station EUI-48")
        }
    }

    impl Link for Station<'_, '_> {
        type Error = Error;
        async fn send(&mut self, to: Address, data: &[u8]) -> Result<(), Error> {
            if !(1..=LIMIT).contains(&data.len()) {
                return Err(Error::Length);
            }
            if !self.radio.peer_exists(&to) {
                self.radio
                    .add_peer(PeerInfo {
                        interface: EspNowWifiInterface::Station,
                        peer_address: to,
                        lmk: None,
                        channel: Some(self.channel),
                        encrypt: false,
                    })
                    .map_err(Error::Radio)?;
            }
            self.radio.send_async(&to, data).await.map_err(Error::Radio)
        }
        fn poll(&mut self, visit: impl FnOnce(Address, Packet<'_>)) -> bool {
            let Some(data) = self.radio.receive() else {
                return false;
            };
            let Some(packet) = Packet::parse(data.data()) else {
                return false;
            };
            visit(data.info.src_address, packet);
            true
        }
    }
}
