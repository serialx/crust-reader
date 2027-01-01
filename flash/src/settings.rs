use crate::{
    Error, Result,
    format::{I64, INDEX, U8, U32},
    nvs::Store,
};
use embedded_storage::nor_flash::MultiwriteNorFlash;

/// The only settings exposed to the application. Use an exclusive borrow of
/// the NVS region for each operation. A flash error never becomes "missing".
pub struct Settings<F>(pub(crate) F);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vcom {
    pub count: u8,
    /// Newest first, as in FreeInkDisplay's VcomHistory.
    pub readings: [u8; 3],
}

impl Vcom {
    fn bytes(self) -> [u8; 4] {
        [
            self.count,
            self.readings[0],
            self.readings[1],
            self.readings[2],
        ]
    }
}

impl<F: MultiwriteNorFlash> Settings<F> {
    pub fn new(partition: F) -> Self {
        Self(partition)
    }

    fn read<const N: usize>(&mut self, ns: &[u8], key: &[u8], kind: u8) -> Result<Option<[u8; N]>> {
        let mut bytes = [0; N];
        match Store::open(&mut self.0)?.get(ns, key, kind, &mut bytes)? {
            None => Ok(None),
            Some(n) if n == N => Ok(Some(bytes)),
            _ => Err(Error::Length),
        }
    }

    pub fn device_override(&mut self) -> Result<Option<u8>> {
        Ok(self.read::<1>(b"cphw", b"dev_ovr", U8)?.map(|b| b[0]))
    }

    pub fn detected_device(&mut self) -> Result<Option<u8>> {
        Ok(self.read::<1>(b"cphw", b"dev_det", U8)?.map(|b| b[0]))
    }

    pub fn cache_device(&mut self, value: u8) -> Result<()> {
        Store::open(&mut self.0)?.set(b"cphw", b"dev_det", U8, &[value])
    }

    pub fn screen_type(&mut self) -> Result<Option<u8>> {
        Ok(self
            .read::<1>(b"hw_calib", b"screenType", U8)?
            .map(|b| b[0]))
    }

    pub fn power_profile(&mut self) -> Result<Option<u8>> {
        Ok(self
            .read::<1>(b"a4_hardware", b"power_profile", U8)?
            .map(|b| b[0]))
    }

    pub fn clock_floor(&mut self) -> Result<Option<i64>> {
        Ok(self.read(b"cptime", b"floor", I64)?.map(i64::from_le_bytes))
    }

    pub fn raise_clock_floor(&mut self, seconds: i64) -> Result<()> {
        if self.clock_floor()?.is_none_or(|old| seconds > old) {
            Store::open(&mut self.0)?.set(b"cptime", b"floor", I64, &seconds.to_le_bytes())?;
        }
        Ok(())
    }

    pub fn device_secret(&mut self) -> Result<Option<[u8; 32]>> {
        self.read(b"devid", b"secret", INDEX)
    }

    /// The caller supplies fresh entropy on first use only. An unreadable or
    /// previously provisioned identity must never be silently replaced.
    pub fn provision(&mut self, secret: &[u8; 32]) -> Result<()> {
        if self.device_secret()?.is_some() {
            return Err(Error::AlreadySet);
        }
        Store::open(&mut self.0)?.set(b"devid", b"secret", INDEX, secret)
    }

    pub fn vcom(&mut self) -> Result<Option<Vcom>> {
        let previous = self.read::<4>(b"freeink_epd", b"vcom_prev", U32)?;
        let bytes = match previous {
            Some(b) => Some(b),
            // The SDK discards an incorrectly sized or overfull history.
            // An invalid transaction backup, however, must block a save.
            None => match self.read::<4>(b"freeink_epd", b"vcom_hist", INDEX) {
                Ok(Some([4..=255, ..])) | Err(Error::Length) => None,
                other => other?,
            },
        };
        let Some([count, a, b, c]) = bytes else {
            return Ok(None);
        };
        if count > 3 {
            return Err(Error::Corrupt);
        }
        Ok(Some(Vcom {
            count,
            readings: [a, b, c],
        }))
    }

    pub fn save_vcom(&mut self, value: Vcom) -> Result<()> {
        if value.count > 3 {
            return Err(Error::Length);
        }
        let previous = self.vcom()?.map_or([0; 4], Vcom::bytes);
        let mut db = Store::open(&mut self.0)?;
        db.set(b"freeink_epd", b"vcom_prev", U32, &previous)?;
        db.set(b"freeink_epd", b"vcom_hist", INDEX, &value.bytes())?;
        db.remove(b"freeink_epd", b"vcom_prev")
    }
}

impl<F: MultiwriteNorFlash> Settings<F> {
    /// Only the esp-hal keyboard host owns this versioned blob. NimBLE and
    /// the SDK keep their own records when switching firmware.
    pub fn keyboard_bonds<const N: usize>(&mut self) -> Result<Option<[u8; N]>> {
        self.read(b"crust-ble", b"bonds-v1", INDEX)
    }

    pub fn save_keyboard_bonds(&mut self, image: &[u8]) -> Result<()> {
        Store::open(&mut self.0)?.set(b"crust-ble", b"bonds-v1", INDEX, image)
    }
}
