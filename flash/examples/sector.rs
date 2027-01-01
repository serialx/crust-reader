//! Destructive hardware fixture for an exclusive session with a RAM backup.
//! No update, OTA, card, radio, or display paths. Never distribute this image.
#![cfg_attr(target_arch = "riscv32", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(not(target_arch = "riscv32"))]
fn main() {}

#[cfg(target_arch = "riscv32")]
mod c3 {
    use esp_bootloader_esp_idf::partitions::{
        DataPartitionSubType::{Coredump, Nvs},
        FlashRegion, PARTITION_TABLE_MAX_LEN,
        PartitionType::Data,
        read_partition_table,
    };
    use esp_hal::{delay::Delay, flash::Flash};
    use esp_println::println;

    esp_bootloader_esp_idf::esp_app_desc!();

    const LAST: u32 = 0xf000;

    fn program(flash: &mut FlashRegion<'_, '_>, bytes: &[u8; 4096]) -> bool {
        if flash.erase(LAST, LAST + 4096).is_err() || flash.write(LAST, bytes).is_err() {
            return false;
        }
        let mut check = [0; 256];
        bytes
            .as_chunks::<256>()
            .0
            .iter()
            .enumerate()
            .all(|(i, part)| {
                flash.read(LAST + 256 * i as u32, &mut check).is_ok() && &check == part
            })
    }

    fn sector(mut flash: FlashRegion<'_, '_>) -> bool {
        let mut saved = [0; 4096];
        if flash.read(LAST, &mut saved).is_err() {
            return false;
        }
        let mut pattern = [0; 4096];
        for (i, byte) in pattern.iter_mut().enumerate() {
            *byte = (i as u8) ^ 0x5a;
        }
        let verified = program(&mut flash, &pattern);
        program(&mut flash, &saved) && verified
    }

    #[esp_hal::main]
    fn main() -> ! {
        let p = esp_hal::init(esp_hal::Config::default());
        let mut flash = Flash::new(p.FLASH, Default::default()).unwrap();
        let mut buffer = [0; PARTITION_TABLE_MAX_LEN];
        let table = read_partition_table(&mut flash, &mut buffer).unwrap();
        assert_eq!(table.booted_partition().unwrap().unwrap().offset(), 0x10000);
        let dump = table.find_partition(Data(Coredump)).unwrap().unwrap();
        let nvs = table.find_partition(Data(Nvs)).unwrap().unwrap();
        assert_eq!(
            (dump.offset(), dump.len(), dump.flags()),
            (0xff0000, 0x10000, 0)
        );
        assert_eq!((nvs.offset(), nvs.len(), nvs.flags()), (0x9000, 0x5000, 0));
        assert!(sector(dump.as_flash_region(&mut flash).unwrap()));
        crust_flash::test_entry(nvs.as_flash_region(&mut flash).unwrap()).unwrap();
        finish("FLASH sector restored and NVS removed")
    }

    fn finish(message: &str) -> ! {
        loop {
            println!("{}", message);
            Delay::new().delay_millis(300);
        }
    }

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        finish("FLASH test failed")
    }
}
