use crust_board::ntp::{self, Datagram};
use std::{net::UdpSocket, thread, time::Duration};

struct Local(UdpSocket);
impl Datagram for Local {
    async fn exchange(
        &self,
        host: &str,
        port: u16,
        packet: &[u8],
        response: &mut [u8],
    ) -> Option<usize> {
        assert_eq!((host, port), ("pool.ntp.org", 123));
        self.0.send(packet).ok()?;
        self.0.recv(response).ok()
    }
}
#[test]
fn utc_through_wrap_and_rejection_of_unsynchronized_and_partial_replies() {
    let remote = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let local = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    local.connect(remote.local_addr().unwrap()).unwrap();
    for s in [&remote, &local] {
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    }
    let server = thread::spawn(move || {
        for (header, seconds, n) in [
            (0x24, u32::MAX, 48),
            (0x24, 1, 48),
            (0x24, 1, 46),
            (0xe4, 1, 48),
        ] {
            let mut reply = [0; 48];
            let (len, from) = remote.recv_from(&mut reply).unwrap();
            assert_eq!(len, 48);
            assert_eq!(reply[0], 35);
            assert!(reply[1..].iter().all(|&v| v == 0));
            reply[0] = header;
            reply[1] = 2;
            reply[40..44].copy_from_slice(&seconds.to_be_bytes());
            remote.send_to(&reply[..n], from).unwrap();
        }
    });
    let client = Local(local);
    for expected in [Some(2_085_978_495), Some(2_085_978_497), None, None] {
        assert_eq!(
            embassy_futures::block_on(ntp::sample(&client, ntp::POOL)),
            expected
        );
    }
    server.join().unwrap();
}
