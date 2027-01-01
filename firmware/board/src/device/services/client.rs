//! Guest diagnostics do not print names or radio addresses, even on a debug build.
use super::c_char;

#[unsafe(no_mangle)]
extern "C" fn xp_net_addresses(ap: bool, _: *const c_char, _: *const c_char) {
    esp_println::println!("Web server ready ap={}", ap);
}
#[unsafe(no_mangle)]
extern "C" fn xp_net_connected(_: *const c_char) {
    esp_println::println!("WiFi connected");
}

// Software reset reclaims the radio heap. The one-hot target and two input
// flags are consumed once on boot. No flash or SD write is involved.
const TAG: u32 = 0x4e455400;
#[cfg(not(feature = "esp32c61"))]
#[esp_hal::ram(unstable(rtc_fast, persistent))]
static RESUME: portable_atomic::AtomicU32 = portable_atomic::AtomicU32::new(0);

#[unsafe(no_mangle)]
extern "C" fn board_network_arm(target: u8, suppress: bool, light: bool) {
    let target = u32::from(target);
    let flags = (u32::from(suppress) << 2) | (u32::from(light) << 3);
    RESUME.store(TAG | target | flags, portable_atomic::Ordering::Release);
}

#[unsafe(no_mangle)]
extern "C" fn board_network_boot() -> u8 {
    use esp_hal::rtc_cntl::SocResetReason::CoreSw;
    let value = RESUME.swap(0, portable_atomic::Ordering::AcqRel);
    if !matches!(esp_hal::system::reset_reason(), Some(CoreSw | Cpu0Sw))
        || value & !63 != TAG
        || !matches!(value & 0x33, 1 | 2 | 16 | 32)
        || super::super::protection::crust_boot_crash()
    {
        return 0;
    }
    value as u8
}

#[cfg(not(feature = "esp32s3"))]
use esp_hal::rtc_cntl::SocResetReason::Cpu0Sw;
#[cfg(feature = "esp32s3")]
use esp_hal::rtc_cntl::SocResetReason::CpuSw as Cpu0Sw;

// The C61 has no RTC fast RAM. Only software resets preserve these words.
// SAFETY: preview/runtime.x reserves the section outside the cleared BSS.
#[cfg(feature = "esp32c61")]
#[unsafe(link_section = ".boot_memo")]
static RESUME: portable_atomic::AtomicU32 = portable_atomic::AtomicU32::new(0);
