use crust_board::server::nearby::{Address, Kind, LIMIT, Link, Packet, Progress, Role};
use std::{
    io,
    net::{Ipv4Addr, UdpSocket},
    time::Duration,
};

struct Local(UdpSocket);
const PEER: Address = [7; 6];

impl Link for Local {
    type Error = io::Error;
    async fn send(&mut self, to: Address, data: &[u8]) -> io::Result<()> {
        assert_eq!(to, PEER);
        assert_eq!(self.0.send(data)?, data.len());
        Ok(())
    }
    fn poll(&mut self, visit: impl FnOnce(Address, Packet<'_>)) -> bool {
        let mut data = [0; LIMIT + 1];
        let n = self.0.recv(&mut data).unwrap();
        let Some(packet) = Packet::parse(&data[..n]) else {
            return false;
        };
        visit(PEER, packet);
        true
    }
}

#[test]
fn peer_session_rejects_duplicate_chunks_and_acknowledgements() {
    let socket = || {
        let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        s
    };
    let (s, r) = (socket(), socket());
    s.connect(r.local_addr().unwrap()).unwrap();
    r.connect(s.local_addr().unwrap()).unwrap();
    let (mut s, mut r) = (Local(s), Local(r));
    let mut sender = Progress::new(Role::Sender, 19, 9, 224);
    let mut receiver = Progress::new(Role::Receiver, 19, 9, 1024);
    let mut buf = [0; LIMIT];
    for chunk in [b"1234".as_slice(), b"56789"] {
        let data = Packet {
            kind: Kind::Data,
            session: 19,
            sequence: sender.next_sequence(),
            body: chunk,
        };
        embassy_futures::block_on(s.send(PEER, data.write(&mut buf).unwrap())).unwrap();
        assert!(r.poll(|peer, packet| {
            assert_eq!(peer, PEER);
            assert_eq!(packet, data);
            assert!(!sender.receive(&packet));
            assert!(!receiver.acknowledge(
                &Packet {
                    kind: Kind::Ack,
                    sequence: packet.sequence + 1,
                    body: &[],
                    ..packet
                },
                chunk,
            ));
            assert!(receiver.receive(&packet));
            assert!(!receiver.receive(&packet));
        }));
        let ack = Packet {
            kind: Kind::Ack,
            session: 19,
            sequence: receiver.next_sequence(),
            body: &[],
        };
        embassy_futures::block_on(r.send(PEER, ack.write(&mut buf).unwrap())).unwrap();
        assert!(s.poll(|_, packet| {
            assert!(sender.acknowledge(&packet, chunk));
            assert!(!sender.acknowledge(&packet, chunk));
        }));
    }
    assert_eq!(receiver.crc32(), 0xcbf4_3926);
    assert_eq!(sender.crc32(), receiver.crc32());
    assert_eq!(sender.chunk(), 0);
    assert!(!receiver.receive(&Packet {
        kind: Kind::Data,
        session: 19,
        sequence: 2,
        body: b"too long"
    }));
    embassy_futures::block_on(s.send(PEER, b"short")).unwrap();
    assert!(!r.poll(|_, _| panic!("short packet reached receiver")));
}

#[test]
fn sdk_header_and_limits() {
    let data = Packet {
        kind: Kind::Data,
        session: 0x1234_5678,
        sequence: 0x1122_3344,
        body: b"abc",
    };
    let mut b = [0; LIMIT];
    let packet = data.write(&mut b).unwrap();
    assert_eq!(
        packet,
        b"CIFT\x01\x06\x03\0\x78\x56\x34\x12\x44\x33\x22\x11abc"
    );
    assert_eq!(Packet::parse(packet), Some(data));
    for i in 0..packet.len() {
        assert_eq!(Packet::parse(&packet[..i]), None);
    }
    for (off, value) in [(0, 1), (4, 2), (5, 0), (5, 11), (6, 4)] {
        let mut bad = packet.to_vec();
        bad[off] = value;
        assert_eq!(Packet::parse(&bad), None);
    }
    let full = Packet {
        kind: Kind::Offer,
        session: 1,
        sequence: 0,
        body: &[0; LIMIT - 16],
    };
    assert!(full.write(&mut b[..LIMIT - 1]).is_none());
    assert_eq!(full.write(&mut b).unwrap().len(), LIMIT);
    assert!(
        Packet {
            body: &[0; LIMIT - 15],
            ..full
        }
        .write(&mut b)
        .is_none()
    );
    assert_eq!(Progress::new(Role::Sender, 1, 4096, 1).chunk(), 224);
    assert_eq!(Progress::new(Role::Receiver, 1, 4096, 4096).chunk(), 1024);
}
