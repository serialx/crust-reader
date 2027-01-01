//! One central, one link, one GATT client. The controller lives only for
//! the interval from the application's begin request through shutdown.
use crate::{Bond, Layout, Peer};
use bt_hci::{param::LeAdvReportsIter, transport::Transport};
use core::cell::Cell;
use embassy_futures::select::{Either, select};
use embassy_sync::{blocking_mutex::raw::NoopRawMutex, signal::Signal};
use embassy_time::{Duration, Timer, with_timeout};
use heapless::Vec;
use trouble_host::prelude::*;

type Pool = DefaultPacketPool;
type Radio<T> = ExternalController<T, 4>;
type Client<'a, T> = GattClient<'a, Radio<T>, Pool, 16>;

#[derive(Clone, Copy)]
pub enum Command {
    Scan(u32),
    Connect(Peer),
    Idle,
    Stop,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Failure {
    Controller,
    Timeout,
    Connection,
    NotHid,
    Security,
    Input,
    Storage,
    Memory,
}

/// Callbacks run only on the BLE executor. Never hold a model guard across
/// an await. The transport owns timing, the application owns key mapping.
pub trait Port {
    fn ready(&self, address: Address);
    fn next(&self) -> impl Future<Output = Command>;
    fn advertisement(&self, address: Address, rssi: i8, data: &[u8]);
    fn scan_finished(&self);
    fn saved(&self, address: Address) -> Option<BondInformation>;
    fn save(&self, bond: Bond) -> bool;
    fn linked(&self, peer: Peer, layout: Layout);
    fn report(&self, id: u8, data: &[u8]);
    fn down(&self, failure: Option<Failure>);
}

struct Advertisements<'a, P> {
    port: &'a P,
    looking_for: Cell<Option<Identity>>,
    current: Signal<NoopRawMutex, Address>,
}
impl<P: Port> EventHandler for Advertisements<'_, P> {
    fn on_adv_reports(&self, reports: LeAdvReportsIter<'_>) {
        for r in reports.flatten() {
            let addr = Address::new(r.addr_kind, r.addr);
            if let Some(identity) = self.looking_for.get() {
                if identity.match_address(&addr) {
                    self.current.signal(addr);
                }
            } else {
                self.port.advertisement(addr, r.rssi, r.data);
            }
        }
    }
}

pub async fn run<T: Hci>(transport: T, port: &impl Port) -> Result<(), Failure> {
    let mut resources = HostResources::<Pool, 1, 0, 1, 1>::new();
    let stack = trouble_host::new(
        Radio::new(crate::security::Encryption::new(transport)),
        &mut resources,
    )
    .set_io_capabilities(IoCapabilities::NoInputNoOutput)
    .set_secure_connections_only(false)
    .build();
    let mut runner = stack.runner();
    let handler = Advertisements {
        port,
        looking_for: Cell::new(None),
        current: Signal::new(),
    };
    match select(
        runner.run_with_handler(&handler),
        commands(&stack, &handler),
    )
    .await
    {
        Either::First(_) => Err(Failure::Controller),
        Either::Second(result) => result,
    }
}

async fn commands<T: Hci>(
    stack: &Stack<'_, Radio<T>, Pool>,
    handler: &Advertisements<'_, impl Port>,
) -> Result<(), Failure> {
    let port = handler.port;
    let address = with_timeout(Duration::from_secs(3), async {
        loop {
            if let Some(addr) = stack.get_local_address() {
                break addr;
            }
            Timer::after_millis(2).await;
        }
    })
    .await
    .map_err(|_| Failure::Controller)?;
    port.ready(address);
    let mut central = stack.central();
    let mut command = port.next().await;
    loop {
        command = match command {
            Command::Stop => return Ok(()),
            Command::Idle => port.next().await,
            Command::Scan(ms) => {
                let mut scanner = Scanner::new(&mut central);
                let session = scanner
                    .scan(&ScanConfig {
                        interval: Duration::from_millis(160),
                        window: Duration::from_millis(160),
                        ..Default::default()
                    })
                    .await
                    .map_err(|_| Failure::Controller)?;
                let next = with_timeout(Duration::from_millis(ms.into()), port.next()).await;
                session.stop().await;
                port.scan_finished();
                next.unwrap_or(Command::Idle)
            }
            Command::Connect(peer) => {
                // Only supply keys for the selected peer. Don't carry an
                // incomplete pairing into a retry or past Forget.
                if let Some(info) = port.saved(peer.addr) {
                    stack
                        .add_bond_information(info)
                        .map_err(|_| Failure::Storage)?;
                }
                let outcome =
                    select(port.next(), connect(stack, &mut central, peer, handler)).await;
                handler.looking_for.set(None);
                let identity = stack.with_bond_information(|list| list.first().map(|b| b.identity));
                if let Some(id) = identity {
                    stack
                        .remove_bond_information(id)
                        .map_err(|_| Failure::Storage)?;
                }
                match outcome {
                    Either::First(next) => {
                        port.down(None);
                        next
                    }
                    Either::Second(result) => {
                        port.down(result.err());
                        Command::Idle
                    }
                }
            }
        };
    }
}

async fn connect<T: Hci>(
    stack: &Stack<'_, Radio<T>, Pool>,
    central: &mut Central<'_, Radio<T>, Pool>,
    peer: Peer,
    handler: &Advertisements<'_, impl Port>,
) -> Result<(), Failure> {
    let port = handler.port;
    let mut target = peer.addr;
    // With one target Trouble issues a direct LE Create Connection.
    // Resolve a rotating private address before dialing. Keep the original
    // name and address in the settings and mapping table.
    if let Some(info) = port.saved(peer.addr)
        && info.identity.irk.is_some()
        && peer.addr.kind == AddrKind::RANDOM
        && peer.addr.addr.raw()[5] >> 6 == 1
    {
        handler.current.reset();
        handler.looking_for.set(Some(info.identity));
        let mut scanner = Scanner::new(central);
        let session = scanner
            .scan(&ScanConfig {
                active: false,
                ..Default::default()
            })
            .await
            .map_err(|_| Failure::Controller)?;
        let found = with_timeout(Duration::from_secs(4), handler.current.wait()).await;
        session.stop().await;
        handler.looking_for.set(None);
        target = found.map_err(|_| Failure::Timeout)?;
    }
    let config = ConnectConfig {
        scan_config: ScanConfig {
            filter_accept_list: &[target],
            ..Default::default()
        },
        connect_params: RequestedConnParams {
            min_connection_interval: Duration::from_millis(15),
            max_connection_interval: Duration::from_millis(30),
            max_latency: 0,
            supervision_timeout: Duration::from_secs(8),
            ..Default::default()
        },
    };
    let conn = with_timeout(Duration::from_secs(8), central.connect(&config))
        .await
        .map_err(|_| Failure::Timeout)?
        .map_err(|_| Failure::Connection)?;
    conn.set_bondable(true).map_err(|_| Failure::Security)?;
    let client = Client::new(stack, &conn)
        .await
        .map_err(|_| Failure::Connection)?;
    let result = select(link(stack, &conn, &client, peer, port), client.task()).await;
    match result {
        Either::First(result) => result,
        Either::Second(_) => Err(Failure::Connection),
    }
}

// Same bounds as the SDK's ConnParamsPolicy.h. A sleepy peripheral needs
// latency, while a chapter render needs eight seconds of supervision.
fn requested(mut p: RequestedConnParams) -> Option<RequestedConnParams> {
    p.supervision_timeout = p
        .supervision_timeout
        .clamp(Duration::from_secs(8), Duration::from_secs(32));
    (p.is_valid() && p.max_connection_interval <= Duration::from_millis(100) && p.max_latency <= 30)
        .then_some(p)
}

async fn event<T: Hci>(
    stack: &Stack<'_, Radio<T>, Pool>,
    conn: &Connection<'_, Pool>,
) -> Result<ConnectionEvent, Failure> {
    loop {
        match conn.next().await {
            ConnectionEvent::RequestConnectionParams(request) => {
                let result = if let Some(params) = requested(request.params().clone()) {
                    request.accept(Some(&params), stack).await
                } else {
                    request.reject(stack).await
                };
                result.map_err(|_| Failure::Connection)?;
            }
            ConnectionEvent::BondLost | ConnectionEvent::PairingFailed(_) => {
                return Err(Failure::Security);
            }
            ev => return Ok(ev),
        }
    }
}

async fn secure<T: Hci>(
    stack: &Stack<'_, Radio<T>, Pool>,
    conn: &Connection<'_, Pool>,
    saved: Option<BondInformation>,
) -> Result<BondInformation, Failure> {
    // A peer may already have sent Security Request during service discovery.
    // request_security joins an existing procedure on the same connection.
    conn.request_security().map_err(|_| Failure::Security)?;
    loop {
        match event(stack, conn).await? {
            ConnectionEvent::Disconnected { .. } => return Err(Failure::Connection),
            ConnectionEvent::PairingComplete {
                security_level,
                bond,
            } if security_level.encrypted() => {
                // On resumption Trouble sends PairingComplete without a new bond
                // before Encrypted. Only the latter confirms the stored key.
                if saved.is_some() && bond.is_none() {
                    continue;
                }
                let info = bond.filter(|b| b.is_bonded).ok_or(Failure::Security)?;
                if saved.as_ref().is_some_and(|old| old.ltk != info.ltk) {
                    return Err(Failure::Security);
                }
                return Ok(info);
            }
            ConnectionEvent::Encrypted { security_level, .. }
                if security_level.encrypted() && saved.is_some() =>
            {
                return saved.ok_or(Failure::Security);
            }
            _ => {}
        }
    }
}

async fn link<T: Hci>(
    stack: &Stack<'_, Radio<T>, Pool>,
    conn: &Connection<'_, Pool>,
    client: &Client<'_, T>,
    peer: Peer,
    port: &impl Port,
) -> Result<(), Failure> {
    let mut listener = client.listen_all().map_err(|_| Failure::Input)?;
    let inputs = with_timeout(Duration::from_secs(30), async {
        let hid = Uuid::new_short(0x1812);
        // As in BleKeyboardHost::hasHidService, some remotes only list
        // HID in Read By Group Type, never in Find By Type Value.
        let service = match client.services_by_uuid(&hid).await {
            Ok(mut services) if !services.is_empty() => services.swap_remove(0),
            _ => client
                .services()
                .await
                .map_err(|_| Failure::NotHid)?
                .into_iter()
                .find(|s| s.uuid() == hid)
                .ok_or(Failure::NotHid)?,
        };
        let saved = port.saved(peer.addr);
        let info = secure(stack, conn, saved.clone()).await?;
        let (inputs, layout) = subscribe(client, &service).await?;
        if !conn.security_level().is_ok_and(|l| l.encrypted()) {
            return Err(Failure::Security);
        }
        if saved.is_none() && !port.save(Bond { peer, info }) {
            return Err(Failure::Storage);
        }
        port.linked(peer, layout);
        Ok(inputs)
    })
    .await
    .map_err(|_| Failure::Timeout)??;

    loop {
        match select(event(stack, conn), listener.next()).await {
            Either::First(ev) => {
                if matches!(ev?, ConnectionEvent::Disconnected { .. }) {
                    return Ok(());
                }
            }
            Either::Second(note) => {
                if let Some((_, id)) = inputs.iter().find(|(h, _)| *h == note.handle()) {
                    port.report(*id, note.as_ref());
                }
            }
        }
    }
}

type Inputs = Vec<(u16, u8), 4>;

async fn subscribe<T: Hci>(
    client: &Client<'_, T>,
    service: &ServiceHandle,
) -> Result<(Inputs, Layout), Failure> {
    use CharacteristicProp::{Notify, Read, Write, WriteWithoutResponse};
    let chars = client
        .characteristics::<32>(service)
        .await
        .map_err(|_| Failure::Input)?;
    let find = |uuid| chars.iter().find(|c| c.uuid == Uuid::new_short(uuid));
    if let Some(mode) = find(0x2a4e)
        && mode.props.any(&[Write, WriteWithoutResponse])
    {
        let _ = client
            .write_handle_without_response(mode.handle, &[1])
            .await;
    }
    let mut layout = Layout::default();
    if let Some(map) = find(0x2a4b)
        && map.props.any(&[Read])
    {
        let mut bytes = [0; 512];
        if let Ok(n) = client.read_handle(map.handle, &mut bytes).await {
            layout = Layout::parse(&bytes[..n]);
        }
    }
    let mut inputs = Inputs::new();
    for c in &chars {
        if inputs.is_full() || c.uuid != Uuid::new_short(0x2a4d) || !c.props.any(&[Notify]) {
            continue;
        }
        let Some(cccd) = c.cccd_handle else { continue };
        let mut reference = [0, 1];
        if let Ok(desc) = client
            .descriptor_by_uuid::<[u8], [u8]>(c, &Uuid::new_short(0x2908))
            .await
        {
            let _ = client.read_descriptor(&desc, &mut reference).await;
        }
        if reference[1] == 1 && client.write_handle(cccd, &[1, 0]).await.is_ok() {
            let _ = inputs.push((c.handle, reference[0]));
        }
    }
    if inputs.is_empty() {
        let boot = find(0x2a22)
            .filter(|c| c.props.any(&[Notify]))
            .ok_or(Failure::Input)?;
        let cccd = boot.cccd_handle.ok_or(Failure::Input)?;
        client
            .write_handle(cccd, &[1, 0])
            .await
            .map_err(|_| Failure::Input)?;
        layout.boot();
        let _ = inputs.push((boot.handle, 0));
    }
    Ok((inputs, layout))
}

pub trait Hci: Transport<Error: From<bt_hci::ReadHciError<core::convert::Infallible>>> {}
impl<T: Transport<Error: From<bt_hci::ReadHciError<core::convert::Infallible>>>> Hci for T {}
