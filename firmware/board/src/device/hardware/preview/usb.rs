//! One PHY. Drop the serial future and return its pins before starting
//! OTG. The application restarts after a raw session (main.cpp:238-249).
use super::*;
use core::sync::atomic::{AtomicBool, Ordering::SeqCst};
use crust_drivers::drive::{Medium, Session, inquiry};
use embassy_futures::select::select3;
use embassy_usb::{
    Builder,
    class::msc::device::{MscClass, State, StopReason},
};
use esp_hal::{
    peripherals::{GPIO19, GPIO20, USB_DEVICE, USB_FS},
    usb::otg::{Usb, embassy_usb_device::Driver},
};

pub struct Ports {
    pub serial: USB_DEVICE<'static>,
    pub otg: USB_FS<'static>,
    pub dp: GPIO20<'static>,
    pub dm: GPIO19<'static>,
}

static SESSION: Session = Session::idle();
static HANDOFF: Channel<CriticalSectionRawMutex, Ports, 1> = Channel::new();
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn active() -> bool {
    ACTIVE.load(SeqCst)
}

#[embassy_executor::task]
pub async fn serial(mut pins: Ports) {
    let serial = UsbSerialJtag::new(
        pins.serial.reborrow(),
        pins.dp.reborrow(),
        pins.dm.reborrow(),
        Default::default(),
    )
    .unwrap()
    .into_async();
    console::until_stopped(serial).await;
    HANDOFF.send(pins).await;
}

#[unsafe(no_mangle)]
extern "C" fn xp_usb_begin() -> bool {
    call(70, 0, 0, 0, 0) == 1
}
#[unsafe(no_mangle)]
extern "C" fn xp_usb_state() -> u8 {
    SESSION.status() as u8
}
#[unsafe(no_mangle)]
extern "C" fn xp_usb_suspended() -> bool {
    SESSION.suspended()
}
#[unsafe(no_mangle)]
extern "C" fn xp_usb_disconnect() -> bool {
    active() && call(71, 0, 0, 0, 0) == 1
}
#[unsafe(no_mangle)]
extern "C" fn xp_usb_end() {
    if active() {
        call(71, 0, 0, 0, 0);
    }
}

fn product() -> &'static str {
    match env!("CRUST_PROFILE") {
        "ws397" => "CrossPoint_WS397",
        "x4pro" => "CrossPoint_X4_Pro",
        "x4c" => "CrossPoint_X4_Classic",
        "metalio_eink4" => "CrossPoint_Metalio_EInk4",
        "papermono" => "CrossPoint_Paper_Mono",
        "eego_a4" => "CrossPoint_EEGO_A4",
        "picco" => "CrossPoint_Picco",
        _ => unreachable!(),
    }
}

async fn commands(pad: &Pad, panel: &mut Panel, bus: &Bus) {
    loop {
        let r = QUEUE.receive().await;
        let result = match r.op {
            33 => pad.lock().await.battery().await.map_or(ERROR, u64::from),
            #[cfg(feature = "papermono")]
            45 => pad.lock().await.panel_reset(r.arg != 0).await.is_some() as u64,
            40..=49 => panel.operation(r, &mut *bus.lock().await).await,
            50..=52 => input(pad, r).await,
            60 => pad.lock().await.usb().await as u64,
            71 => {
                // The executor also owns the disk. Never cancel a sector transfer.
                while SESSION.busy() {
                    Timer::after_millis(1).await;
                }
                return;
            }
            _ => ERROR,
        };
        reply(result);
    }
}

async fn run<D: sd::BlockWrite>(
    pins: &mut Ports,
    disk: &mut Medium<'_, D>,
    pad: &Pad,
    panel: &mut Panel,
    bus: &Bus,
) {
    let usb = Usb::new_fs(pins.otg.reborrow(), pins.dp.reborrow(), pins.dm.reborrow());
    let mut fifo = [0; 256];
    let driver = Driver::new(usb, &mut fifo, Default::default());
    let mut cfg = embassy_usb::Config::new(0x303a, 0x0002);
    cfg.manufacturer = Some("CrossPoint");
    cfg.product = Some(product());
    cfg.device_release = 0x0100;
    cfg.max_power = 500;
    cfg.self_powered = true;
    // USB.cpp:163-168 uses the base MAC, twelve uppercase hex digits.
    let mut serial = [0u8; 12];
    let hex = b"0123456789ABCDEF";
    for (out, byte) in serial
        .chunks_exact_mut(2)
        .zip(crust_flash::c3::station_address())
    {
        out[0] = hex[usize::from(byte >> 4)];
        out[1] = hex[usize::from(byte & 15)];
    }
    cfg.serial_number = core::str::from_utf8(&serial).ok();
    let mut descriptors = [0; 256];
    let mut bos = [0; 128];
    let mut control = [0; 64];
    let mut handler = &SESSION;
    let mut state = State::new();
    let mut builder = Builder::new(
        driver,
        cfg,
        &mut descriptors,
        &mut bos,
        &mut [],
        &mut control,
    );
    builder.handler(&mut handler);
    let mut class = MscClass::new(&mut builder, &mut state, inquiry());
    let mut device = builder.build();
    reply(1);
    let transfer = async {
        if let StopReason::Ejected = class.run(disk, &mut [0; 512]).await {
            SESSION.eject();
        }
        core::future::pending::<()>().await
    };
    select3(device.run(), transfer, commands(pad, panel, bus)).await;
    device.disable().await;
}

pub async fn begin<D: sd::BlockWrite>(
    card: Card<crust_drivers::card::Disk<D>>,
    pad: &Pad,
    panel: &mut Panel,
    bus: &Bus,
) -> u64 {
    let Ok(disk) = card.unmount().await else {
        return 0;
    };
    let Some(mut disk) = SESSION.attach(disk.into_inner()).await else {
        return 0;
    };
    ACTIVE.store(true, SeqCst);
    console::shutdown().await;
    let mut pins = HANDOFF.receive().await;
    run(&mut pins, &mut disk, pad, panel, bus).await;
    // UsbSerialJtagHandoff.cpp:46-60. HAL selects OTG in fs_common_init
    // but dropping the bus does not switch the mux back to Serial/JTAG.
    LPWR::regs().usb_conf().modify(|_, w| {
        w.sw_hw_usb_phy_sel()
            .clear_bit()
            .sw_usb_phy_sel()
            .clear_bit()
            .usb_pad_enable()
            .clear_bit()
    });
    USB_DEVICE::regs()
        .conf0()
        .modify(|_, w| w.phy_sel().clear_bit().usb_pad_enable().clear_bit());
    {
        let _dp = Output::new(pins.dp.reborrow(), Level::Low, OutputConfig::default());
        let _dm = Output::new(pins.dm.reborrow(), Level::Low, OutputConfig::default());
        Timer::after_millis(50).await;
    }
    let _port = UsbSerialJtag::new(pins.serial, pins.dp, pins.dm, Default::default());
    ACTIVE.store(false, SeqCst);
    // The begin reply was issued at attach. The outer loop now replies
    // to the disconnect that ended commands().
    1
}
