//! Standalone compatibility image. No radio, card, display or application.
#![cfg_attr(target_arch = "riscv32", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(not(target_arch = "riscv32"))]
fn main() {}

#[cfg(target_arch = "riscv32")]
mod c3 {
    use crust_flash::{c3::ReaderFlash, update::Device};
    use esp_bootloader_esp_idf::partitions::PARTITION_TABLE_MAX_LEN;
    use esp_hal::flash::Flash;
    use esp_println::println;

    esp_bootloader_esp_idf::esp_app_desc!();

    #[esp_hal::main]
    fn main() -> ! {
        let p = esp_hal::init(
            esp_hal::Config::default().with_cpu_clock(esp_hal::clock::CpuClock::max()),
        );
        println!("FLASH started CROSSPOINT-BOARD-V1:x4;");
        let mut flash = Flash::new(p.FLASH, Default::default()).unwrap();
        let mut table_buf = [0; PARTITION_TABLE_MAX_LEN];
        let mut device = ReaderFlash::open(&mut flash, &mut table_buf).unwrap();
        println!("booted {:?}", device.running());
        check_settings(&mut device);
        #[cfg(feature = "round-trip")]
        return_to_product(&mut device);
        finish("FLASH passed")
    }

    // The session also compares every live entry to its in-memory snapshot.
    #[cfg(feature = "reader-test")]
    fn check_settings(device: &mut ReaderFlash<'_, '_>) {
        assert_eq!(device.running(), crust_flash::update::Slot::Second);
        let mut settings = device.settings().unwrap();
        settings.detected_device().unwrap();
        settings.device_override().unwrap();
        settings.screen_type().unwrap();
        settings.power_profile().unwrap();
        settings.vcom().unwrap();
        settings.clock_floor().unwrap();
        settings.device_secret().unwrap();
        println!("FLASH settings read");
    }

    #[cfg(not(feature = "reader-test"))]
    fn check_settings(device: &mut ReaderFlash<'_, '_>) {
        use esp_hal::time::Instant;
        let mut settings = device.settings().unwrap();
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
    }

    // The embedded old BIN is a test-only stream fixture. The real
    // callers will supply an SD file or an HTTP response with the same API.
    #[cfg(feature = "round-trip")]
    fn return_to_product(device: &mut ReaderFlash<'_, '_>) {
        use crust_flash::{
            Error,
            update::{self, Slot, UpdateError},
        };
        use embassy_futures::block_on;
        use embedded_io_async::{ErrorType, Read};
        use esp_hal::time::Instant;
        const PRODUCT: &[u8] = include_bytes!(env!("FLASH_PRODUCT_BIN"));
        struct Damaged(&'static [u8]);
        impl ErrorType for Damaged {
            type Error = core::convert::Infallible;
        }
        impl Read for Damaged {
            async fn read(&mut self, bytes: &mut [u8]) -> Result<usize, Self::Error> {
                let n = self.0.read(bytes).await?;
                if n > 0 && self.0.is_empty() {
                    bytes[n - 1] ^= 1;
                }
                Ok(n)
            }
        }
        assert_eq!(device.running(), Slot::Second);
        update::confirm(device).unwrap();
        println!("FLASH confirmed");
        let mut buf = [0; update::BLOCK];
        // Avoid an additional erase of the actual reader's fallback image.
        #[cfg(feature = "reader-test")]
        let result = block_on(update::validate(
            device.target(),
            &mut Damaged(PRODUCT),
            PRODUCT.len(),
            &mut buf,
        ));
        #[cfg(not(feature = "reader-test"))]
        let result = block_on(update::install(
            device,
            &mut Damaged(PRODUCT),
            PRODUCT.len(),
            &mut buf,
            |_| {},
        ));
        assert_eq!(result, Err(UpdateError::Image(Error::Digest)));
        println!("FLASH rejected damaged SHA");
        let start = Instant::now();
        let mut old = PRODUCT;
        let slot = block_on(update::install(
            device,
            &mut old,
            PRODUCT.len(),
            &mut buf,
            |_| {},
        ))
        .unwrap();
        assert_eq!(slot, Slot::First);
        println!("FLASH product write us {}", start.elapsed().as_micros());
    }
    fn finish(message: &str) -> ! {
        loop {
            println!("{}", message);
            esp_hal::delay::Delay::new().delay_millis(500);
        }
    }

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        finish("FLASH failed")
    }
}
