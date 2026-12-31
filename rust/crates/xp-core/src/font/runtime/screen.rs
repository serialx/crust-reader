#![forbid(unsafe_code)]
//! Screen capture transitions. The owner lends flags by value and keeps the scan buffer private.
use super::{FontCacheOwner, ScanMode};

impl FontCacheOwner {
    pub fn begin_file_metrics(&self) -> bool {
        if !self.begin_screen() {
            return false;
        }
        self.set_scan_mode(ScanMode::FileMetrics);
        true
    }

    pub fn file_metrics(&self) -> bool {
        matches!(
            self.scan_mode(),
            ScanMode::FileMetrics | ScanMode::MissingFilePixels
        )
    }

    // Keep declared metric dependencies when switching to the clipped pixel set.
    pub fn bind_file_metrics(&self) -> bool {
        self.set_scan_mode(match self.scan_mode() {
            ScanMode::FileMetrics => ScanMode::ScanningPixels,
            ScanMode::MissingFilePixels => ScanMode::MissingPixels,
            _ => return false,
        });
        true
    }

    pub fn begin_pixel_check(&self) -> bool {
        if self.scan_mode() != ScanMode::None {
            return false;
        }
        self.set_scan_warning(false);
        self.set_scan_mode(ScanMode::CheckingPixels);
        true
    }

    pub fn begin_pixel_scan(&self) -> bool {
        if !self.begin_screen() {
            return false;
        }
        self.set_scan_mode(ScanMode::ScanningPixels);
        true
    }

    pub fn scanning_pixels(&self) -> bool {
        matches!(
            self.scan_mode(),
            ScanMode::ScanningPixels | ScanMode::MissingPixels
        )
    }

    /// Preserve the recorded groups for the shallow prewarm after all glyph loans end.
    pub fn take_pixel_scan(&self) -> bool {
        if self.scanning_pixels() {
            self.set_scan_mode(ScanMode::CollectingScreen);
            return true;
        }
        false
    }

    pub fn checking_pixels(&self) -> bool {
        self.scan_mode() == ScanMode::CheckingPixels || self.scanning_pixels()
    }

    pub fn reject_pixels(&self) {
        match self.scan_mode() {
            ScanMode::FileMetrics | ScanMode::MissingFilePixels => {
                self.set_scan_mode(ScanMode::MissingFilePixels)
            }
            ScanMode::ScanningPixels | ScanMode::MissingPixels => {
                self.set_scan_mode(ScanMode::MissingPixels)
            }
            _ => self.set_scan_warning(true),
        }
    }

    pub fn pixels_valid(&self) -> bool {
        let mode = self.scan_mode();
        mode != ScanMode::MissingPixels
            && (mode != ScanMode::CheckingPixels || !self.scan_warning())
    }

    pub fn screen_resident(&self) -> bool {
        matches!(
            self.scan_mode(),
            ScanMode::ResidentScreen
                | ScanMode::FileMetrics
                | ScanMode::MissingFilePixels
                | ScanMode::CheckingPixels
                | ScanMode::ScanningPixels
                | ScanMode::MissingPixels
        )
    }

    pub fn collecting_screen(&self) -> bool {
        self.scan_mode() == ScanMode::CollectingScreen
    }

    pub fn decline_screen(&self) {
        if self.collecting_screen() {
            self.set_scan_mode(ScanMode::DeclinedScreen);
        }
    }

    pub fn end_screen(&self) {
        if matches!(
            self.scan_mode(),
            ScanMode::CollectingScreen
                | ScanMode::ResidentScreen
                | ScanMode::FileMetrics
                | ScanMode::MissingFilePixels
                | ScanMode::CheckingPixels
                | ScanMode::ScanningPixels
                | ScanMode::MissingPixels
                | ScanMode::DeclinedScreen
        ) {
            self.set_scan_mode(ScanMode::None);
        }
    }
}
