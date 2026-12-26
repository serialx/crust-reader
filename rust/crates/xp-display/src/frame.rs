#![forbid(unsafe_code)]
//! A synchronous plane source. The caller freezes content through all replays.
use crate::constants::INVALID;

pub trait Source {
    /// Maximum native rows that fit the caller-owned scratch.
    fn rows(&self) -> u16;
    /// Resident sources may paint while SPI is selected. The consumer copies or sends each loan before repainting.
    fn paint(&mut self, y: u16, rows: u16) -> Result<&[u8], u32>;
}

pub struct Frame<'a> {
    pub(crate) resident: bool,
    #[cfg(feature = "uc8253")]
    pub(crate) columns: Option<(u8, u8)>,
    bytes: &'a [u8],
    source: Option<&'a mut dyn Source>,
}
impl<'a> Frame<'a> {
    pub fn buffered(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            resident: false,
            #[cfg(feature = "uc8253")]
            columns: None,
            source: None,
        }
    }
    pub fn streamed(source: &'a mut dyn Source) -> Result<Self, u32> {
        if source.rows() == 0 {
            return Err(INVALID);
        }
        Ok(Self {
            bytes: &[],
            resident: false,
            #[cfg(feature = "uc8253")]
            columns: None,
            source: Some(source),
        })
    }
    #[cfg(feature = "ssd1677-resident")]
    pub fn set_resident(&mut self) {
        self.resident = true;
    }
    pub fn available(&self, size: usize) -> bool {
        self.source.is_some() || self.bytes.len() >= size
    }
    pub fn is_streamed(&self) -> bool {
        self.source.is_some()
    }
    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }
    pub fn source(&mut self) -> Option<&mut (dyn Source + 'a)> {
        self.source.as_deref_mut()
    }
}

/// Keep CS asserted across the seven bottom-to-top bands of a resident X3 plane.
#[cfg(any(feature = "uc8253", feature = "uc8279-x3"))]
pub(crate) fn x3_resident_plane<B: crate::Bus>(
    bus: &mut B,
    command: u8,
    source: &mut dyn Source,
    send: impl FnMut(&mut B, &[u8]) -> Result<(), u32>,
) -> Result<(), u32> {
    x3_resident_planes(bus, &[command], source, send, |_| {})
}

#[cfg(any(feature = "uc8253", feature = "uc8279-x3"))]
pub(crate) fn x3_resident_planes<B: crate::Bus>(
    bus: &mut B,
    commands: &[u8],
    source: &mut dyn Source,
    mut send: impl FnMut(&mut B, &[u8]) -> Result<(), u32>,
    mut between: impl FnMut(&mut B),
) -> Result<(), u32> {
    for (index, &command) in commands.iter().enumerate() {
        let mut end = 528;
        while end > 0 {
            let y = (end - 1) / 80 * 80;
            // The previous band is in the transfer buffer. Paint before waiting for its final bytes.
            let paint = source.paint(y, end - y);
            if end == 528 && index != 0 {
                let drain = bus.reverse_band(&[]);
                bus.txn_end();
                drain?;
                between(bus);
            }
            let data = match paint {
                Ok(data) if data.len() == usize::from(end - y) * 99 => data,
                _ => {
                    if end != 528 {
                        let _ = bus.reverse_band(&[]);
                        bus.txn_end();
                    }
                    return Err(INVALID);
                }
            };
            if end == 528 {
                bus.cmd(command);
                bus.txn_begin();
            }
            if let Err(error) = send(bus, data) {
                bus.txn_end();
                return Err(error);
            }
            end = y;
        }
    }
    let result = bus.reverse_band(&[]);
    bus.txn_end();
    result
}
