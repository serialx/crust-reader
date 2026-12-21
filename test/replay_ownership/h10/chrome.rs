//! Captured operands for host replay. Font measurement and sensor reads belong
//! to the caller and are lazy so a retry or saved receipt can skip them.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub percent: u16,
    pub charging: bool,
    pub clock: Option<String>,
}

#[derive(Default)]
pub struct Header {
    sampled: Option<Sample>,
}

impl Header {
    // One instance per update, shared by every font attempt.
    pub fn capture(
        &mut self,
        theme: u8,
        title: Option<&str>,
        frozen: Option<&Sample>,
        saved: Option<&Sample>,
        read: impl FnOnce() -> Sample,
    ) -> Option<Sample> {
        if title.is_none() && theme == 3 {
            return None;
        }
        Some(
            frozen
                .or(saved)
                .unwrap_or_else(|| self.sampled.get_or_insert_with(read))
                .clone(),
        )
    }
}

pub enum Hints {
    Physical,
    Logical {
        buttons: [u8; 4],
        roles: [u8; 4],
        swapped: bool,
    },
}

impl Hints {
    pub fn capture(&self, mut labels: [&str; 4]) -> [String; 4] {
        let Self::Logical {
            buttons,
            roles,
            swapped,
        } = self
        else {
            return labels.map(str::to_owned);
        };
        if *swapped {
            labels.swap(2, 3);
        }
        buttons.map(|button| {
            roles
                .iter()
                .position(|&role| role == button)
                .map_or("", |i| labels[i])
                .to_owned()
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Metrics {
    pub width: u16,
    pub font: i32,
    pub bold: bool,
    pub generation: u32,
}

// The owner supplies the same title while this cut is valid. Offsets are bytes.
#[derive(Default)]
pub struct Cut(Option<(Metrics, u16)>);

impl Cut {
    pub fn fit(
        &mut self,
        title: &str,
        metrics: Metrics,
        measure: impl FnOnce() -> String,
    ) -> String {
        if let Some((key, n)) = self.0 {
            if key == metrics
                && usize::from(n) < title.len()
                && title.is_char_boundary(usize::from(n))
            {
                return format!("{}…", &title[..usize::from(n)]);
            }
        }
        let line = measure();
        self.0 = line
            .strip_suffix('…')
            .filter(|s| {
                !s.is_empty()
                    && title.starts_with(s)
                    && s.len() < title.len()
                    && line != title
                    && line.len() <= u16::MAX as usize
            })
            .map(|s| (metrics, s.len() as u16));
        line
    }

    pub fn bytes(&self) -> u16 {
        self.0.map_or(0, |(_, n)| n)
    }
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub screen: (i32, i32),
    pub hints: i32,
    pub status: i32,
    pub caption_width: i32,
    pub padding: i32,
}

#[derive(Clone, Copy)]
pub struct Preview {
    pub layout: Layout,
    pub title: &'static str,
    pub battery: bool,
    pub percent: bool,
    pub clock: bool,
    pub available: bool,
}

pub struct Frozen {
    pub preview: Preview,
    pub sample: Sample,
    pub layout_percent: u16,
}

impl Preview {
    pub fn height(&self) -> i32 {
        self.layout.screen.1 - self.layout.hints
    }

    pub fn caption(&self) -> (i32, i32) {
        let l = self.layout;
        (
            (l.screen.0 - l.caption_width) / 2,
            self.height() - l.status - l.padding,
        )
    }

    pub fn digits(&self) -> bool {
        self.battery && self.percent || self.available && self.clock
    }

    // Availability at layout reserves digits. The clock can change before commit.
    pub fn commit(
        self,
        scan: impl FnOnce() -> bool,
        install: impl FnOnce() -> bool,
        power: impl FnOnce() -> (u16, bool),
        time: impl FnOnce() -> Option<String>,
    ) -> Option<Frozen> {
        if !scan() || !install() {
            return None;
        }
        let (percent, charging) = self.battery.then(power).unwrap_or_default();
        let clock = self.clock.then(time).flatten();
        Some(Frozen {
            preview: self,
            sample: Sample {
                percent,
                charging,
                clock,
            },
            layout_percent: if self.percent { percent } else { 0 },
        })
    }
}
