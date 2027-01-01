//! The executor owns the controller, link and flash. Guest threads can
//! inspect short snapshots, signal a change, or sleep waiting for shutdown.
use super::{
    hardware::{Flash, nvs},
    millis,
};
use allocator_api2::boxed::Box;
use core::cell::RefCell;
use crust_bluetooth::{
    Address, Bond, BondInformation, Bonds, Command, Failure, Layout, Peer, Port, Reconnect,
    Reports, Scan,
};
use crust_board::{c3::RADIO, radio::WIFI_DEMAND};
use embassy_futures::select::{Either, select};
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex, once_lock::OnceLock, signal::Signal,
};
use esp_radio::ble::controller::BleConnector;
use esp_sync::NonReentrantMutex;

mod guest;
#[cfg(feature = "ble_scan")]
pub(super) mod probe;

#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Off,
    Starting,
    Running,
    Stopping,
}

#[derive(Default)]
struct State {
    phase: Phase,
    scan: Scan,
    scanning: bool,
    bonds: Bonds,
    reconnect: Reconnect,
    connecting: Option<Address>,
    linked: Option<Peer>,
    reports: Reports,
    failure: Option<Failure>,
    forget: Option<Address>,
}

static STATE: OnceLock<NonReentrantMutex<State>> = OnceLock::new();
static FORGET: Signal<CriticalSectionRawMutex, ()> = Signal::new();
static START: Signal<CriticalSectionRawMutex, ()> = Signal::new();
static COMMAND: Signal<CriticalSectionRawMutex, Command> = Signal::new();

pub(super) fn init() {
    STATE.get_or_init(|| NonReentrantMutex::new(State::default()));
}
fn edit<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.try_get().unwrap().with(f)
}

struct Keyboard<'a>(&'a RefCell<Flash>);
impl Keyboard<'_> {
    fn load(&self) -> Option<Bonds> {
        match nvs(&mut self.0.borrow_mut())?.keyboard_bonds().ok()? {
            Some(image) => Bonds::decode(&image),
            None => Some(Bonds::default()),
        }
    }
    fn commit(&self, bonds: Bonds) -> bool {
        let ok = nvs(&mut self.0.borrow_mut())
            .is_some_and(|mut s| s.save_keyboard_bonds(&bonds.encode()).is_ok());
        if ok {
            edit(|s| s.bonds = bonds);
        }
        ok
    }
    fn forget(&self) {
        if let Some(addr) = edit(|s| s.forget) {
            let mut bonds = edit(|s| s.bonds.clone());
            bonds.forget(addr);
            let saved = self.commit(bonds);
            edit(|s| {
                if saved {
                    s.reconnect.forget(addr, millis());
                } else {
                    s.failure = Some(Failure::Storage);
                }
                s.forget = None;
            });
        }
    }
}

impl Port for Keyboard<'_> {
    fn ready(&self, _address: Address) {
        edit(|s| {
            if s.phase == Phase::Starting {
                s.phase = Phase::Running;
            }
        });
    }
    async fn next(&self) -> Command {
        // Forget changes the stored table even if some other keyboard is
        // streaming notifications. Only cancel a pending dial of that peer.
        loop {
            match select(COMMAND.wait(), FORGET.wait()).await {
                Either::First(command) => return command,
                Either::Second(()) => {
                    let cancel = edit(|s| s.forget.is_some() && s.forget == s.connecting);
                    self.forget();
                    if cancel {
                        return Command::Idle;
                    }
                }
            }
        }
    }
    fn advertisement(&self, addr: Address, rssi: i8, data: &[u8]) {
        edit(|s| {
            if s.scanning {
                s.scan.observe(addr, rssi, data);
            }
        });
    }
    fn scan_finished(&self) {
        edit(|s| s.scanning = false);
    }
    fn saved(&self, addr: Address) -> Option<BondInformation> {
        edit(|s| s.bonds.find(addr).map(|b| b.info.clone()))
    }
    fn save(&self, bond: Bond) -> bool {
        let mut table = edit(|s| s.bonds.clone());
        table.remember(bond) && self.commit(table)
    }
    fn linked(&self, peer: Peer, layout: Layout) {
        edit(|s| {
            s.connecting = None;
            s.linked = Some(peer);
            s.reports = Reports::new(layout);
            s.failure = None;
        });
    }
    fn report(&self, id: u8, data: &[u8]) {
        let now = millis();
        edit(|s| s.reports.ingest(id, data, now));
    }
    fn down(&self, failure: Option<Failure>) {
        let now = millis();
        edit(|s| {
            if s.linked.take().is_some() {
                s.reconnect.dropped(now);
            } else {
                s.reconnect.failed(now);
                if failure.is_some() {
                    s.failure = failure;
                }
            }
            s.reports = Reports::default();
            s.connecting = None;
        });
    }
}

async fn session(port: &impl Port) -> Result<(), Failure> {
    let ports = RADIO.get().await;
    let mut lease = ports.try_bluetooth().map_err(|_| Failure::Controller)?;
    if WIFI_DEMAND.requested() {
        return Err(Failure::Controller);
    }
    let connector =
        BleConnector::new(lease.reborrow(), Default::default()).map_err(|_| Failure::Controller)?;
    // The GATT tables, SMP state and packet queues have a radio
    // lifetime. Return the future's storage before releasing BT.
    let host = Box::try_new(crust_bluetooth::run(connector, port)).map_err(|_| Failure::Memory)?;
    match select(WIFI_DEMAND.wait_for(true), Box::into_pin(host)).await {
        Either::First(()) => Ok(()),
        Either::Second(result) => result,
    }
}

pub(super) async fn serve(flash: &RefCell<Flash>) {
    let keyboard = Keyboard(flash);
    loop {
        START.wait().await;
        let result = async {
            let bonds = keyboard.load().ok_or(Failure::Storage)?;
            edit(|s| s.bonds = bonds);
            session(&keyboard).await
        }
        .await;
        keyboard.forget();
        edit(|s| {
            *s = State {
                failure: result.err(),
                ..State::default()
            }
        });
    }
}
