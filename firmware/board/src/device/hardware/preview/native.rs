//! SDMMC slot 1 on S3. Retain ownership of all pads while mounted so
//! Picco can park them before dropping the shared display/card supply.
use super::*;
use crust_drivers::{native_sd::Slot, sd::BlockDevice};
use esp_hal::{
    gpio::AnyPin,
    sdmmc::{SdHostController, Slot as HostSlot},
};

pub(super) struct Native {
    pub host: SdHostController<'static>,
    pub wires: [Option<AnyPin<'static>>; 6],
    #[cfg(feature = "metalio_eink4")]
    pub _dat3: Input<'static>,
}

type Disk<'a> = crust_drivers::card::Disk<
    Slot<sdio::DefaultBlockDevice<sdio::sd::Card, HostSlot<'a, 1, Async>, Delay>>,
>;

impl Native {
    pub async fn mount(&mut self, pad: &Pad) -> Option<Card<Disk<'_>>> {
        // MetalioEInk4Board.h:22, SdmmcBlockDevice.cpp:25-43. DAT3
        // stays an input with pull-up, including during CMD0.
        #[cfg(feature = "metalio_eink4")]
        Timer::after_millis(1).await;
        let [clk, cmd, d0, d1, d2, d3] = &mut self.wires;
        let mut slot = self
            .host
            .slot::<1>(Default::default())
            .ok()?
            .with_clk(clk.as_mut()?.reborrow())
            .with_cmd(cmd.as_mut()?.reborrow())
            .with_data0(d0.as_mut()?.reborrow());
        if fact!("sdmmc.busWidth") == 4 {
            slot = slot
                .with_data1(d1.as_mut()?.reborrow())
                .with_data2(d2.as_mut()?.reborrow())
                .with_data3(d3.as_mut()?.reborrow());
        }
        let mut disk = Slot(sdio::BlockDevice::new_uninit_sd_card(
            slot.into_async(),
            Delay,
        ));
        // SdmmcBlockDevice.cpp:112-136. An initialized card may still
        // fail the first real read. Retry the entire acquisition.
        for _ in 0..4 {
            pad.lock().await.prepare_card().await;
            if disk.0.reacquire(40_000_000).await.is_ok()
                && disk.read_block(0, &mut [0; 512]).await.is_ok()
            {
                return crust_drivers::card::mount(disk).await.ok();
            }
        }
        None
    }

    pub fn park(self) {
        #[cfg(feature = "picco")]
        for wire in self.wires.into_iter().flatten() {
            let mut output = drive(wire, false);
            output.set_pad_hold(true);
        }
    }
}
