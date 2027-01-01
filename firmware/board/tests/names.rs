use crust_board::server::{Destination, GATEWAY, Leases, captive, mdns};
use std::net::{Ipv4Addr, UdpSocket};
use std::time::Duration;

fn exchange(packet: &[u8], handle: impl FnOnce(&[u8], &mut [u8]) -> Option<usize>) -> Vec<u8> {
    let socket = || {
        let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        s
    };
    let server = socket();
    let client = socket();
    client.connect(server.local_addr().unwrap()).unwrap();
    client.send(packet).unwrap();
    let mut request = [0; 576];
    let mut reply = [0; 576];
    let (n, peer) = server.recv_from(&mut request).unwrap();
    let n = handle(&request[..n], &mut reply).unwrap();
    server.send_to(&reply[..n], peer).unwrap();
    let n = client.recv(&mut request).unwrap();
    request[..n].to_vec()
}

#[test]
fn wildcard_and_negative_caching() {
    let mut query = b"AB\x01\0\0\x01\0\0\0\0\0\x01\x03www\x04test\0\0\x01\0\x01".to_vec();
    let mut out = [0; 512];
    for i in 0..query.len() {
        assert_eq!(captive(&query[..i], &mut out), None);
    }
    query.extend([0, 0, 41, 2, 0, 0, 0, 0, 0, 0, 0]);
    for kind in [1, 255, 28] {
        query[23] = kind;
        let reply = exchange(&query, captive);
        assert_eq!(&reply[..6], b"AB\x81\0\0\x01");
        assert_eq!(&reply[10..12], &[0, 0]);
        assert_eq!(&reply[12..26], &query[12..26]);
        assert_eq!(captive(&query, &mut out[..reply.len() - 1]), None);
        if kind == 28 {
            assert_eq!(&reply[6..10], &[0, 0, 0, 1]);
            assert_eq!(&reply[28..30], &[0, 6]);
            assert!(reply.ends_with(&5u32.to_be_bytes()));
        } else {
            assert_eq!(reply[7], 1);
            assert_eq!(&reply[26..38], &[192, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
            assert_eq!(&reply[38..], &GATEWAY);
        }
        assert_eq!(captive(&reply, &mut out), None);
    }
}

#[test]
fn multicast_and_unicast() {
    let mut query = b"AB\0\0\0\x01\0\0\0\0\0\0\x0aCrossPoint\x05local\0\0\x01\0\x01".to_vec();
    let ip = [10, 1, 2, 3];
    let mut out = [0; 512];
    let reply = exchange(&query, |packet, buf| {
        let (n, to) = mdns(packet, 5353, ip, buf)?;
        assert_eq!(to, Destination::Group);
        Some(n)
    });
    assert_eq!(&reply[..8], &[0, 0, 132, 0, 0, 0, 0, 1]);
    assert!(reply.ends_with(&ip));
    assert_eq!(mdns(&reply, 5353, ip, &mut out), None);
    assert_eq!(
        mdns(&query, 1234, ip, &mut out).unwrap().1,
        Destination::Sender
    );
    assert_eq!(&out[..6], b"AB\x84\0\0\x01");
    query[5] = 2;
    query[31] = 28;
    query.extend([192, 12, 0, 1, 128, 1]);
    assert_eq!(
        mdns(&query, 5353, ip, &mut out).unwrap().1,
        Destination::Sender
    );
    query[13] = b'y';
    assert_eq!(mdns(&query, 5353, ip, &mut out), None);
    query[12..14].copy_from_slice(&[192, 12]);
    assert_eq!(mdns(&query, 5353, ip, &mut out), None);
}

fn request(id: u8, kind: u8) -> Vec<u8> {
    let mut packet = vec![0; 236];
    packet[..3].copy_from_slice(&[1, 1, 6]);
    packet[4] = 42;
    packet[28] = id;
    packet.extend([99, 130, 83, 99, 0, 53, 1, kind]);
    packet
}

#[test]
fn lease_renew_release_expire_and_nak() {
    let mut leases = Leases::default();
    let mut out = [0; 576];
    for id in 1..=4 {
        let answer = exchange(&request(id, 1), |p, b| leases.answer(7, p, b));
        assert_eq!(answer[4], 42);
        assert_eq!(answer[19], id + 1);
        assert_eq!(answer[242], 2);
        for code in [3, 6, 54] {
            assert!(
                answer
                    .windows(6)
                    .any(|w| w[..2] == [code, 4] && w[2..] == GATEWAY)
            );
        }
        let mut renew = request(id, 3);
        renew.extend([50, 4]);
        renew.extend(&answer[16..20]);
        renew.push(255);
        leases.answer(7, &renew, &mut out).unwrap();
        assert_eq!(out[242], 5);
        renew[249] = 20;
        leases.answer(8, &renew, &mut out).unwrap();
        assert_eq!(out[242], 6);
    }
    assert_eq!(leases.answer(9, &request(2, 7), &mut out), None);
    leases.answer(10, &request(5, 1), &mut out).unwrap();
    assert_eq!(out[19], 3);
    leases.answer(7208, &request(6, 1), &mut out).unwrap();
    assert_eq!(out[19], 2);
    let mut truncated = request(7, 1);
    truncated.extend([50, 4, 1]);
    assert_eq!(leases.answer(7210, &truncated, &mut out), None);
    assert_eq!(leases.answer(7210, &request(7, 1), &mut out[..299]), None);
}
