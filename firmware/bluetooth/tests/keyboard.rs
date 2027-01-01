//! In-memory HCI controllers. Real Trouble SMP on the reader and on the SC
//! peer. A legacy-only test peripheral uses fixed, synthetic Just Works data.
//! ATT is scripted so the same keyboard exercises both pairing procedures.
use aes::{
    Aes128,
    cipher::{BlockEncrypt, KeyInit},
};
use bt_hci::{
    ReadHciError,
    transport::{PacketKind, PacketToController, PacketToHost, Transport},
};
use crust_bluetooth::{Bond, Bonds, Command, Failure, Layout, Peer, Port, Reports, Scan, run};
use embassy_futures::{
    select::{Either, select},
    yield_now,
};
use embassy_sync::{blocking_mutex::raw::NoopRawMutex, channel::Channel, signal::Signal};
use embassy_time::{Duration, with_timeout};
use futures::executor::block_on;
use std::{
    cell::{Cell, RefCell},
    convert::Infallible,
    time::Instant,
};
use trouble_host::prelude::*;

const HOST: [u8; 6] = [1; 6];
// Public test vector from trouble-host security_manager/crypto.rs::rpa_test.
const ROTATED: [u8; 6] = [0x92, 0xf2, 0x8f, 0x84, 0x72, 0x4f];
const REMOTE: [u8; 6] = [2; 6];
const LEGACY_RESPONSE: [u8; 7] = [2, 3, 0, 1, 16, 0, 1];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Legacy,
    LegacyPeerFirst,
    Boot,
    NoStorage,
    Private,
    Secure,
    Resume,
    ListOnly,
    PeerFirst,
    Simultaneous,
    WrongKey,
    NoHid,
    NoInput,
    Lost,
}

type Queue = Channel<NoopRawMutex, (PacketKind, Vec<u8>), 32>;

struct Wire {
    endpoints: [Queue; 2],
    mode: Mode,
    pairing_request: Cell<[u8; 7]>,
    key: Cell<[u8; 16]>,
    encrypted: Cell<bool>,
    started: Cell<bool>,
    random: Cell<u8>,
}

impl Wire {
    fn send(&self, to: usize, kind: PacketKind, bytes: Vec<u8>) {
        assert!(self.endpoints[to].try_send((kind, bytes)).is_ok());
    }
    fn event(&self, to: usize, code: u8, payload: &[u8]) {
        self.send(
            to,
            PacketKind::Event,
            [&[code, payload.len() as u8], payload].concat(),
        );
    }
    fn acl(&self, to: usize, cid: u8, payload: &[u8]) {
        let n = payload.len() as u8;
        self.send(
            to,
            PacketKind::AclData,
            [&[1, 0x20, n + 4, 0, n, 0, cid, 0], payload].concat(),
        );
    }
    fn connect(&self, to: usize) {
        let addr = if self.mode == Mode::Private {
            ROTATED
        } else if to == 0 {
            REMOTE
        } else {
            HOST
        };
        self.event(
            to,
            0x3e,
            &[
                &[1, 0, 1, 0, to as u8, u8::from(self.mode == Mode::Private)][..],
                &addr,
                &[18, 0, 0, 0, 32, 3, 0],
            ]
            .concat(),
        );
    }
    fn encrypted(&self, ok: bool) {
        self.encrypted.set(ok);
        let change = [if ok { 0 } else { 6 }, 1, 0, u8::from(ok)];
        self.event(0, 8, &change);
        if self.mode == Mode::Secure {
            self.event(1, 8, &change);
        }
    }

    fn command(&self, side: usize, cmd: &[u8]) {
        let op = u16::from_le_bytes([cmd[0], cmd[1]]);
        let params = &cmd[3..];
        if matches!(op, 0x200d | 0x2019 | 0x0406) {
            self.event(side, 15, &[0, 1, cmd[0], cmd[1]]);
        } else {
            let mut reply = vec![1, cmd[0], cmd[1], 0];
            match op {
                0x1009 => reply.extend(if side == 0 { HOST } else { REMOTE }),
                0x2018 => {
                    self.random.set(self.random.get() + 1);
                    reply.extend([self.random.get(); 8]);
                }
                0x2002 => reply.extend([128, 0, 12]),
                0x200f => reply.push(4),
                0x201a => reply.extend([1, 0]),
                0x204e | 0x202d | 0x2027 | 0x2028 | 0x2029 | 0x0c03 | 0x0c01 | 0x0c63 | 0x2001
                | 0x0c33 | 0x202e | 0x200b | 0x200c => {}
                _ => panic!("unexpected command {op:04x}"),
            }
            self.event(side, 14, &reply);
        }
        match op {
            0x200c if params[0] == 1 && self.mode == Mode::Private => {
                // A stranger first, then the selected keyboard with its rotated RPA.
                for a in [[4; 6], ROTATED] {
                    self.event(0, 0x3e, &[&[2, 1, 0, 1][..], &a, &[0, 213]].concat());
                }
            }
            0x200c if params[0] == 1 => {
                self.event(
                    0,
                    0x3e,
                    &[&[2, 1, 0, 0][..], &REMOTE, &[4, 3, 3, 0x12, 0x18, 220]].concat(),
                );
                self.event(
                    0,
                    0x3e,
                    &[&[2, 1, 4, 0][..], &REMOTE, &[4, 3, 9, b'P', b'T', 220]].concat(),
                );
            }
            0x200d => {
                assert_eq!(
                    &params[6..12],
                    if self.mode == Mode::Private {
                        &ROTATED
                    } else {
                        &REMOTE
                    }
                );
                self.connect(0);
                if self.mode == Mode::Secure {
                    self.connect(1);
                }
            }
            0x2019 => {
                assert!(!self.started.replace(true), "duplicate encryption attempt");
                let key: [u8; 16] = params[12..].try_into().unwrap();
                match self.mode {
                    Mode::Secure => {
                        self.key.set(key);
                        self.event(1, 0x3e, &[&[5, 1, 0][..], &params[2..12]].concat());
                    }
                    Mode::Legacy
                    | Mode::LegacyPeerFirst
                    | Mode::Boot
                    | Mode::NoStorage
                    | Mode::NoInput => {
                        self.encrypted(true);
                        self.acl(0, 6, &[&[6][..], &[42; 16]].concat());
                        self.acl(0, 6, &[7, 13, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
                    }
                    _ => {
                        if key == [42; 16] {
                            assert_eq!(&params[2..12], &[1, 2, 3, 4, 5, 6, 7, 8, 13, 0]);
                        }
                        if self.mode == Mode::Simultaneous {
                            self.acl(0, 6, &[11, 1]);
                        }
                        self.encrypted(key == self.key.get());
                    }
                }
            }
            0x201a => {
                assert_eq!(side, 1);
                assert!(params[2..] == self.key.get(), "SMP keys disagree");
                self.encrypted(true);
            }
            0x0406 => self.event(side, 5, &[0, 1, 0, 0x16]),
            _ => {}
        }
    }

    fn legacy(&self, data: &[u8]) {
        match data[0] {
            1 => {
                self.pairing_request.set(data.try_into().unwrap());
                self.acl(0, 6, &LEGACY_RESPONSE);
            }
            3 => {
                // Core Vol 3 H 2.2.3. Both addresses public, TK=0,
                // test peripheral random=0x55 repeated.
                let cipher = Aes128::new_from_slice(&[0; 16]).unwrap();
                let mut block = [0x55; 16];
                for (b, v) in block.iter_mut().rev().skip(2).zip(
                    self.pairing_request
                        .get()
                        .into_iter()
                        .chain(LEGACY_RESPONSE),
                ) {
                    *b ^= v;
                }
                cipher.encrypt_block((&mut block).into());
                for (b, v) in block.iter_mut().skip(4).zip(HOST.into_iter().chain(REMOTE)) {
                    *b ^= v;
                }
                cipher.encrypt_block((&mut block).into());
                block.reverse();
                self.acl(0, 6, &[&[3][..], &block].concat());
            }
            4 => self.acl(0, 6, &[&[4][..], &[0x55; 16]].concat()),
            _ => panic!("unexpected SMP command {}", data[0]),
        }
    }

    fn att(&self, data: &[u8]) {
        let handle = data[1];
        let missing = [1, data[0], handle, 0, 10];
        let reply: &[u8] = match data[0] {
            2 => {
                if matches!(self.mode, Mode::PeerFirst | Mode::LegacyPeerFirst) {
                    self.acl(0, 6, &[11, 1]);
                }
                &[3, 80, 0]
            }
            6 if self.mode == Mode::Lost => {
                self.event(0, 5, &[0, 1, 0, 8]);
                return;
            }
            6 if handle == 1 && !matches!(self.mode, Mode::NoHid | Mode::ListOnly) => {
                assert_eq!(&data[5..], &[0, 0x28, 0x12, 0x18]);
                &[7, 1, 0, 12, 0]
            }
            6 => &missing,
            16 if handle == 1 && self.mode == Mode::ListOnly => {
                assert_eq!(&data[5..], &[0, 0x28]);
                &[17, 6, 1, 0, 12, 0, 0x12, 0x18, 13, 0, 19, 0, 0x0f, 0x18]
            }
            16 => &missing,
            8 if handle == 1 && self.mode == Mode::Boot => &[9, 7, 10, 0, 16, 11, 0, 0x22, 0x2a],
            8 if handle == 1 => {
                assert!(self.encrypted.get());
                // Protocol Mode, Report Map, output report and input report.
                &[
                    9, 7, 2, 0, 4, 3, 0, 0x4e, 0x2a, 4, 0, 2, 5, 0, 0x4b, 0x2a, 6, 0, 16, 7, 0,
                    0x4d, 0x2a, 10, 0, 16, 11, 0, 0x4d, 0x2a,
                ]
            }
            8 => &missing,
            4 if handle == 8 => &[5, 1, 8, 0, 2, 0x29, 9, 0, 8, 0x29],
            4 if handle == 12 => &[5, 1, 12, 0, 2, 0x29],
            4 => &missing,
            0x52 => {
                assert_eq!(data, &[0x52, 3, 0, 1]);
                return;
            }
            10 if handle == 5 => &[11, 5, 7],
            10 if handle == 9 => &[11, 1, 2],
            18 => {
                assert_eq!(data, &[18, 12, 0, 1, 0]);
                if self.mode == Mode::NoInput {
                    &missing
                } else {
                    self.acl(0, 4, &[19]);
                    self.acl(0, 4, &[27, 11, 0, 0, 0, 79, 0, 0, 0, 0, 0]);
                    return;
                }
            }
            _ => panic!("unexpected ATT operation {} handle {}", data[0], handle),
        };
        self.acl(0, 4, reply);
    }
}

struct Model<'a>(&'a Wire, usize);
type Malformed = ReadHciError<Infallible>;
impl embedded_io::ErrorType for Model<'_> {
    type Error = Malformed;
}
impl Transport for Model<'_> {
    async fn read<'a, P: PacketToHost<'a>>(&self, rx: &'a mut [u8]) -> Result<P, Malformed> {
        yield_now().await;
        let (kind, data) = self.0.endpoints[self.1].receive().await;
        P::read_hci(kind, &mut &data[..], rx)
    }
    async fn write<P: PacketToController>(&self, packet: &P) -> Result<(), Malformed> {
        let mut bytes = vec![0; packet.size()];
        packet.write_hci(&mut bytes[..]).unwrap();
        let wire = self.0;
        match P::KIND {
            PacketKind::Cmd => wire.command(self.1, &bytes),
            PacketKind::AclData => {
                wire.event(self.1, 19, &[1, 1, 0, 1, 0]);
                match bytes[6] {
                    4 => wire.att(&bytes[8..]),
                    6 if wire.mode == Mode::Secure => wire.acl(1 - self.1, 6, &bytes[8..]),
                    6 if matches!(
                        wire.mode,
                        Mode::Legacy
                            | Mode::LegacyPeerFirst
                            | Mode::Boot
                            | Mode::NoStorage
                            | Mode::NoInput
                    ) =>
                    {
                        wire.legacy(&bytes[8..])
                    }
                    6 if wire.mode == Mode::WrongKey => {}
                    _ => panic!("unexpected channel {}", bytes[6]),
                }
            }
            _ => panic!("unexpected packet"),
        }
        Ok(())
    }
}

struct App {
    command: Signal<NoopRawMutex, Command>,
    scan: RefCell<Scan>,
    bonds: RefCell<Bonds>,
    reports: RefCell<Reports>,
    linked: Cell<bool>,
    failed: Cell<Option<Failure>>,
    refuse_save: bool,
    wrote: Cell<bool>,
    start: Cell<Option<Instant>>,
}

impl Port for App {
    fn ready(&self, addr: Address) {
        assert_eq!(*addr.addr.raw(), HOST);
        if let Some(bond) = self.bonds.borrow().entries().first() {
            self.start.set(Some(Instant::now()));
            self.command.signal(Command::Connect(bond.peer));
        } else {
            self.command.signal(Command::Scan(100));
        }
    }
    async fn next(&self) -> Command {
        self.command.wait().await
    }
    fn advertisement(&self, addr: Address, rssi: i8, data: &[u8]) {
        self.scan.borrow_mut().observe(addr, rssi, data);
        let p = self.scan.borrow().peers().next().unwrap();
        if p.name.starts_with(b"PT") {
            self.start.set(Some(Instant::now()));
            self.command.signal(Command::Connect(p));
        }
    }
    fn scan_finished(&self) {
        assert_eq!(self.scan.borrow().peers().len(), 1);
    }
    fn saved(&self, addr: Address) -> Option<BondInformation> {
        self.bonds.borrow().find(addr).map(|b| b.info.clone())
    }
    fn save(&self, b: Bond) -> bool {
        self.wrote.set(true);
        !self.refuse_save && self.bonds.borrow_mut().remember(b)
    }
    fn linked(&self, _: Peer, layout: Layout) {
        println!(
            "connection to subscription {} us",
            self.start.get().unwrap().elapsed().as_micros()
        );
        self.linked.set(true);
        *self.reports.borrow_mut() = Reports::new(layout);
    }
    fn report(&self, id: u8, data: &[u8]) {
        assert!(self.linked.get());
        self.reports.borrow_mut().ingest(id, data, 1);
        self.command.signal(Command::Stop);
    }
    fn down(&self, err: Option<Failure>) {
        self.failed.set(err);
        self.command.signal(Command::Stop);
    }
}

async fn peripheral(wire: &Wire) {
    let mut resources = HostResources::<DefaultPacketPool, 1, 0>::new();
    let stack = trouble_host::new(
        ExternalController::<_, 4>::new(Model(wire, 1)),
        &mut resources,
    )
    .build();
    let mut runner = stack.runner();
    let serve = async {
        let mut remote = stack.peripheral();
        loop {
            if let Some(conn) = remote.try_accept() {
                conn.set_bondable(true).unwrap();
                loop {
                    if let ConnectionEvent::PairingFailed(e) = conn.next().await {
                        panic!("peer pairing {e:?}");
                    }
                }
            }
            yield_now().await;
        }
    };
    let _ = select(runner.run(), serve).await;
    panic!("peripheral stopped")
}

fn exercise(mode: Mode, bonds: Bonds) -> Bonds {
    println!("{mode:?}");
    let key = if mode == Mode::WrongKey {
        [0; 16]
    } else {
        bonds
            .entries()
            .first()
            .map_or([0; 16], |b| b.info.ltk.to_le_bytes())
    };
    let wire = Wire {
        endpoints: [Queue::new(), Queue::new()],
        mode,
        pairing_request: Cell::default(),
        key: Cell::new(key),
        encrypted: Cell::default(),
        started: Cell::default(),
        random: Cell::default(),
    };
    let app = App {
        command: Signal::new(),
        scan: RefCell::default(),
        bonds: RefCell::new(bonds),
        reports: RefCell::default(),
        linked: Cell::default(),
        failed: Cell::default(),
        refuse_save: mode == Mode::NoStorage,
        wrote: Cell::default(),
        start: Cell::default(),
    };
    let central = run(Model(&wire, 0), &app);
    let peer = async {
        if mode == Mode::Secure {
            peripheral(&wire).await;
        }
        core::future::pending::<()>().await;
    };
    let outcome = block_on(with_timeout(Duration::from_secs(2), select(central, peer)))
        .expect("model stalled");
    assert!(matches!(outcome, Either::First(Ok(()))));
    let expected = match mode {
        Mode::WrongKey => Some(Failure::Security),
        Mode::NoStorage => Some(Failure::Storage),
        Mode::NoHid => Some(Failure::NotHid),
        Mode::NoInput => Some(Failure::Input),
        Mode::Lost => Some(Failure::Connection),
        _ => None,
    };
    assert_eq!(app.failed.get(), expected);
    assert_eq!(app.linked.get(), expected.is_none());
    assert_eq!(
        app.wrote.get(),
        matches!(
            mode,
            Mode::Secure | Mode::Legacy | Mode::Boot | Mode::LegacyPeerFirst | Mode::NoStorage
        )
    );
    assert_eq!(
        app.reports.borrow_mut().key().map(|k| k.keycode),
        expected.is_none().then_some(79)
    );
    Bonds::decode(&app.bonds.into_inner().encode()).unwrap()
}

#[test]
fn keyboard_over_hci() {
    for mode in [Mode::Legacy, Mode::Secure] {
        let table = exercise(mode, Bonds::default());
        for reconnect in [
            Mode::Resume,
            Mode::ListOnly,
            Mode::PeerFirst,
            Mode::Simultaneous,
            Mode::WrongKey,
        ] {
            assert!(exercise(reconnect, table.clone()) == table);
        }
    }
    for mode in [Mode::Boot, Mode::LegacyPeerFirst] {
        assert_eq!(exercise(mode, Bonds::default()).entries().len(), 1);
    }
    for mode in [Mode::NoHid, Mode::NoInput, Mode::Lost, Mode::NoStorage] {
        assert!(exercise(mode, Bonds::default()).entries().is_empty());
    }
}

#[test]
fn resume_after_address_rotation() {
    let mut bond = exercise(Mode::Legacy, Bonds::default()).entries()[0].clone();
    bond.peer.addr = Address::random([3, 4, 5, 6, 7, 0x41]);
    bond.info.identity.irk = IdentityResolvingKey::new(0x8b3958c158ed64467bd27bc90d3cf54d);
    let mut table = Bonds::default();
    assert!(table.remember(bond));
    assert!(exercise(Mode::Private, table.clone()) == table);
}
