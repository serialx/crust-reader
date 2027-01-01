//! Trouble 0.8 issue 689. Once LE Enable Encryption has been issued,
//! an overlapping Just Works Security Request for that link is already
//! being fulfilled. Trouble otherwise terminates its runner in this state.
//! Leave the SMP procedure, its outcome, and all stronger requests to
//! Trouble. Remove this transport adapter when the stack handles the race.
use super::host::Hci;
use bt_hci::{
    ControllerToHostPacket, ReadHciError,
    data::AclPacketBoundary,
    event::EventKind,
    transport::{PacketKind, PacketToController, PacketToHost, Transport},
};
use core::cell::Cell;

pub struct Encryption<T> {
    inner: T,
    pending: Cell<Option<u16>>,
}
impl<T> Encryption<T> {
    pub fn new(inner: T) -> Self {
        Self {
            inner,
            pending: Cell::new(None),
        }
    }
}
impl<T: Hci> embedded_io::ErrorType for Encryption<T> {
    type Error = T::Error;
}

impl<T: Hci> Transport for Encryption<T> {
    async fn write<P: PacketToController>(&self, tx: &P) -> Result<(), Self::Error> {
        if P::KIND == PacketKind::Cmd && tx.size() == 31 {
            let mut bytes = [0; 31];
            if tx.write_hci(&mut bytes[..]).is_ok() && bytes[..3] == [0x19, 0x20, 28] {
                self.pending
                    .set(Some(u16::from_le_bytes([bytes[3], bytes[4]])));
            }
        }
        self.inner.write(tx).await
    }

    async fn read<'a, P: PacketToHost<'a>>(&self, rx: &'a mut [u8]) -> Result<P, Self::Error> {
        // A read may have started before the command was sent. Check the
        // current handle after await. Use a separate buffer for cancelled
        // packets so no borrow of the caller's buffer survives a retry.
        let mut scratch = [0; 259];
        loop {
            let packet: ControllerToHostPacket<'_> = self.inner.read(&mut scratch).await?;
            let kind = packet.kind();
            let mut bytes = [0; 263];
            let len = match packet {
                ControllerToHostPacket::Event(ev) => {
                    if matches!(
                        ev.kind,
                        EventKind::EncryptionChangeV1
                            | EventKind::EncryptionChangeV2
                            | EventKind::DisconnectionComplete
                    ) {
                        self.pending.set(None);
                    }
                    bytes[0] = ev.kind.0;
                    bytes[1] = ev.data.len() as u8;
                    bytes[2..2 + ev.data.len()].copy_from_slice(ev.data);
                    2 + ev.data.len()
                }
                ControllerToHostPacket::Acl(acl) => {
                    if self.pending.get() == Some(acl.handle().into_inner())
                        && acl.boundary_flag() != AclPacketBoundary::Continuing
                        && matches!(acl.data(), [2, 0, 6, 0, 0x0b, 0 | 1 | 8 | 9])
                    {
                        continue;
                    }
                    acl.write_hci(&mut bytes[..])
                        .map_err(|_| ReadHciError::BufferTooSmall)?;
                    acl.size()
                }
                // No synchronous or isochronous channels on this HID link.
                _ => return Err(ReadHciError::InvalidValue.into()),
            };
            return Ok(P::read_hci(kind, &mut &bytes[..len], rx)?);
        }
    }
}
