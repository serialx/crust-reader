#![cfg(feature = "drive")]
//! Drive the actual class with USB bulk transfers, including a failed read
//! after removal. The memory card completes a write before its CSW.
use crust_drivers::{
    drive::{Session, Status, inquiry},
    sd::{BlockDevice, BlockWrite},
};
use embassy_futures::block_on;
use embassy_usb::{
    Builder, Config, Handler,
    class::msc::device::{MscClass, State, StopReason},
    driver::*,
};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

#[derive(Default, Clone)]
struct Host {
    requests: Rc<RefCell<VecDeque<Vec<u8>>>>,
    replies: Rc<RefCell<Vec<Vec<u8>>>>,
}
impl Host {
    fn command(&self, tag: u32, cdb: &[u8], length: u32, input: bool) {
        let mut packet = vec![0; 31];
        packet[..4].copy_from_slice(b"USBC");
        packet[4..8].copy_from_slice(&tag.to_le_bytes());
        packet[8..12].copy_from_slice(&length.to_le_bytes());
        packet[12] = if input { 128 } else { 0 };
        packet[14] = cdb.len() as u8;
        packet[15..15 + cdb.len()].copy_from_slice(cdb);
        self.requests.borrow_mut().push_back(packet);
    }
    fn endpoint(&self, c: &EndpointConfig, dir: Direction) -> Pipe {
        Pipe(
            self.clone(),
            EndpointInfo::new(
                EndpointAddress::from_parts(1, dir),
                c.ep_type,
                c.max_packet_size,
                c.interval,
            ),
        )
    }
}
struct Pipe(Host, EndpointInfo);
impl Endpoint for Pipe {
    fn info(&self) -> EndpointInfo {
        self.1
    }
    async fn wait_enabled(&mut self) {}
    fn is_enabled(&self) -> bool {
        true
    }
    async fn set_stalled(&mut self, _: bool) {}
    fn is_stalled(&self) -> bool {
        false
    }
}
impl EndpointOut for Pipe {
    async fn read_transfer(&mut self, buf: &mut [u8]) -> Result<usize, EndpointError> {
        let Some(packet) = self.0.requests.borrow_mut().pop_front() else {
            return core::future::pending().await;
        };
        buf[..packet.len()].copy_from_slice(&packet);
        Ok(packet.len())
    }
}
impl EndpointIn for Pipe {
    async fn write_transfer(&mut self, buf: &[u8], _: bool) -> Result<(), EndpointError> {
        self.0.replies.borrow_mut().push(buf.to_vec());
        Ok(())
    }
}
impl<'a> Driver<'a> for Host {
    type EndpointOut = Pipe;
    type EndpointIn = Pipe;
    type Bus = Self;
    fn max_speed(&self) -> Speed {
        Speed::Full
    }
    fn alloc_endpoint_out(&mut self, c: &EndpointConfig) -> Result<Pipe, EndpointAllocError> {
        Ok(self.endpoint(c, Direction::Out))
    }
    fn alloc_endpoint_in(&mut self, c: &EndpointConfig) -> Result<Pipe, EndpointAllocError> {
        Ok(self.endpoint(c, Direction::In))
    }
    fn start(self, _: u16) -> Self {
        self
    }
}
// The endpoints are already configured. A bulk command must not use EP0.
impl Bus for Host {
    async fn enable(&mut self) {}
    async fn disable(&mut self) {}
    async fn poll(&mut self) -> Event {
        unreachable!()
    }
    fn control_max_packet_size(&self) -> usize {
        64
    }
    async fn control_data_out(&mut self, _: &mut [u8]) -> Result<usize, EndpointError> {
        unreachable!()
    }
    async fn control_data_in(&mut self, _: &[u8], _: bool) -> Result<(), EndpointDisabledError> {
        unreachable!()
    }
    async fn control_accept(&mut self) {
        unreachable!()
    }
    async fn control_reject(&mut self) {
        unreachable!()
    }
    async fn control_accept_set_address(&mut self, _: u8) {
        unreachable!()
    }
    async fn endpoint_set_enabled(&mut self, _: EndpointAddress, _: bool) {}
    fn endpoint_is_enabled(&mut self, _: EndpointAddress) -> bool {
        true
    }
    async fn endpoint_set_stalled(&mut self, _: EndpointAddress, _: bool) {}
    fn endpoint_is_stalled(&mut self, _: EndpointAddress) -> bool {
        false
    }
    async fn remote_wakeup(&mut self) -> Result<(), Unsupported> {
        Err(Unsupported)
    }
}

struct Card {
    data: [[u8; 512]; 2],
    removed: bool,
}
impl BlockDevice for Card {
    type Error = ();
    async fn num_blocks(&mut self) -> Result<u32, ()> {
        Ok(2)
    }
    async fn read_block(&mut self, lba: u32, buf: &mut [u8; 512]) -> Result<(), ()> {
        if self.removed {
            return Err(());
        }
        *buf = self.data[lba as usize];
        Ok(())
    }
}
impl BlockWrite for Card {
    async fn write_block(&mut self, lba: u32, buf: &[u8; 512]) -> Result<(), ()> {
        if self.removed {
            return Err(());
        }
        self.data[lba as usize] = *buf;
        Ok(())
    }
}

#[test]
fn host_writes_reads_ejects_and_loses_the_card() {
    block_on(async {
        let host = Host::default();
        let mut config = [0; 256];
        let mut bos = [0; 128];
        let mut control = [0; 64];
        let mut state = State::new();
        let mut builder = Builder::new(
            host.clone(),
            Config::new(0x303a, 2),
            &mut config,
            &mut bos,
            &mut [],
            &mut control,
        );
        let mut class = MscClass::new(&mut builder, &mut state, inquiry());
        let _device = builder.build();
        let session = Session::idle();
        let mut disk = session
            .attach(Card {
                data: [[0; 512]; 2],
                removed: false,
            })
            .await
            .unwrap();
        assert_eq!(session.status(), Status::Waiting);
        (&session).configured(true);
        assert_eq!(session.status(), Status::Connected);
        host.command(1, &[0x12, 0, 0, 0, 36, 0], 36, true);
        host.command(2, &[0; 6], 0, false);
        host.command(3, &[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0], 8, true);
        host.command(4, &[0x2a, 0, 0, 0, 0, 1, 0, 0, 1, 0], 512, false);
        host.requests.borrow_mut().push_back(vec![0xab; 512]);
        let read = [0x28, 0, 0, 0, 0, 1, 0, 0, 1, 0];
        host.command(5, &read, 512, true);
        host.command(6, &[0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0], 0, false);
        host.command(7, &[0x1b, 0, 0, 0, 2, 0], 0, false);
        assert_eq!(
            class.run(&mut disk, &mut [0; 512]).await,
            StopReason::Ejected
        );
        session.eject();
        (&session).configured(false);
        assert_eq!(session.status(), Status::Ejected);
        assert_eq!(disk.disk.data[1], [0xab; 512]);
        let replies = host.replies.take();
        assert_eq!(&replies[0][8..36], b"FreeInk SD Card         1.0 ");
        assert!(replies.contains(&vec![0, 0, 0, 1, 0, 0, 2, 0]));
        assert!(replies.contains(&vec![0xab; 512]));
        let csw: Vec<_> = replies
            .iter()
            .filter(|p| p.starts_with(b"USBS"))
            .map(|p| (p[4], p[12]))
            .collect();
        assert_eq!(csw, (1..=7).map(|t| (t, 0)).collect::<Vec<_>>());

        let mut disk = session.attach(disk.disk).await.unwrap();
        (&session).configured(true);
        disk.disk.removed = true;
        host.command(8, &read, 512, true);
        // No more transfers. A failed CSW is sent before asking for another CBW.
        let mut buf = [0; 512];
        let run = class.run(&mut disk, &mut buf);
        assert!(embassy_futures::poll_once(run).is_pending());
        assert_eq!(session.status(), Status::IoError);
        assert!(
            host.replies
                .borrow()
                .iter()
                .any(|p| p.starts_with(b"USBS") && p[4] == 8 && p[12] == 1)
        );
        (&session).configured(false);
        assert_eq!(session.status(), Status::Disconnected);
    })
}
