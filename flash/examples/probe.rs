//! Standalone compatibility image. No radio, card, display or application.
#![cfg_attr(target_arch = "riscv32", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(not(target_arch = "riscv32"))]
fn main() {}

#[cfg(target_arch = "riscv32")]
mod c3 {
    use crust_flash::Settings;
    use esp_bootloader_esp_idf::partitions::{
        DataPartitionSubType, PARTITION_TABLE_MAX_LEN, PartitionType, read_partition_table,
    };
    use esp_hal::{flash::Flash, time::Instant};
    use esp_println::println;

    esp_bootloader_esp_idf::esp_app_desc!();

    #[esp_hal::main]
    fn main() -> ! {
        let p = esp_hal::init(
            esp_hal::Config::default().with_cpu_clock(esp_hal::clock::CpuClock::max()),
        );
        println!("FLASH started");
        let mut flash = Flash::new(p.FLASH, Default::default()).unwrap();
        let mut table_buf = [0; PARTITION_TABLE_MAX_LEN];
        let table = read_partition_table(&mut flash, &mut table_buf).unwrap();
        let boot = table.booted_partition().unwrap().unwrap();
        println!("booted {:x}", boot.offset());
        let entry = table
            .find_partition(PartitionType::Data(DataPartitionSubType::Nvs))
            .unwrap()
            .unwrap();
        assert_eq!((entry.offset(), entry.len()), (0x9000, 0x5000));
        let mut settings = Settings(entry.as_flash_region(&mut flash).unwrap());
        let now = Instant::now();
        assert_eq!(settings.detected_device().unwrap(), Some(2));
        println!("NVS read us {}", now.elapsed().as_micros());
        assert_eq!(settings.clock_floor().unwrap(), Some(1_767_258_000));
        assert_eq!(settings.screen_type().unwrap(), None);
        let now = Instant::now();
        settings.raise_clock_floor(1_767_344_400).unwrap();
        println!("NVS write us {}", now.elapsed().as_micros());
        crust_flash::fixture_screen_type(&mut settings.0).unwrap();
        assert_eq!(settings.screen_type().unwrap(), Some(3));
        assert_eq!(settings.clock_floor().unwrap(), Some(1_767_344_400));
        println!("FLASH passed");
        stop()
    }

    fn stop() -> ! {
        loop {
            core::hint::spin_loop()
        }
    }

    #[panic_handler]
    fn panic(info: &core::panic::PanicInfo) -> ! {
        println!("FLASH failed {}", info);
        stop()
    }
}
