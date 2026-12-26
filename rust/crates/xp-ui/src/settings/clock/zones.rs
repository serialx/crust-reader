//! Append only. The saved clockTimezone byte indexes this list.
#![forbid(unsafe_code)]
use core::ffi::CStr;

pub struct Zone {
    // Store both C strings together so each row needs only one slice.
    text: &'static [u8],
    rule_at: u8,
    pub quarters: i16,
}

macro_rules! zone {
    ($name:literal, $rule:literal, $quarters:literal) => {
        Zone {
            text: concat!($name, "\0", $rule, "\0").as_bytes(),
            rule_at: ($name.len() + 1) as u8,
            quarters: $quarters,
        }
    };
}

pub static TABLE: &[Zone] = &[
    zone!("Midway", "SST11", -44),
    zone!("Honolulu", "HST10", -40),
    zone!("Anchorage", "AKST9AKDT,M3.2.0,M11.1.0", -36),
    zone!("Los Angeles / Vancouver", "PST8PDT,M3.2.0,M11.1.0", -32),
    zone!("Denver / Edmonton", "MST7MDT,M3.2.0,M11.1.0", -28),
    zone!("Phoenix", "MST7", -28),
    zone!("Chicago / Winnipeg", "CST6CDT,M3.2.0,M11.1.0", -24),
    zone!("Mexico City", "CST6", -24),
    zone!("New York / Toronto", "EST5EDT,M3.2.0,M11.1.0", -20),
    zone!("Bogota / Lima", "COT5", -20),
    zone!("Halifax", "AST4ADT,M3.2.0,M11.1.0", -16),
    zone!("Caracas / La Paz", "VET4", -16),
    zone!("Santiago", "CLT4CLST,M9.1.6/24,M4.1.6/24", -16),
    zone!("St. John's", "NST3:30NDT,M3.2.0,M11.1.0", -14),
    zone!("Buenos Aires / Montevideo", "ART3", -12),
    zone!("Sao Paulo", "BRT3", -12),
    zone!("Azores", "AZOT1AZOST,M3.5.0/0,M10.5.0/1", -4),
    zone!("UTC", "UTC0", 0),
    zone!("London / Dublin / Lisbon", "GMT0BST,M3.5.0/1,M10.5.0", 0),
    zone!(
        "Berlin / Paris / Madrid / Rome",
        "CET-1CEST,M3.5.0,M10.5.0/3",
        4
    ),
    zone!("Lagos / Algiers", "WAT-1", 4),
    zone!(
        "Athens / Helsinki / Kyiv",
        "EET-2EEST,M3.5.0/3,M10.5.0/4",
        8
    ),
    zone!("Cairo", "EET-2EEST,M4.5.5/0,M10.5.4/24", 8),
    zone!("Jerusalem", "IST-2IDT,M3.4.4/26,M10.5.0", 8),
    zone!("Johannesburg", "SAST-2", 8),
    zone!("Moscow / Istanbul / Riyadh", "MSK-3", 12),
    zone!("Nairobi", "EAT-3", 12),
    zone!("Tehran", "IRST-3:30", 14),
    zone!("Dubai / Tbilisi", "GST-4", 16),
    zone!("Kabul", "AFT-4:30", 18),
    zone!("Karachi / Tashkent", "PKT-5", 20),
    zone!("India / Colombo", "IST-5:30", 22),
    zone!("Kathmandu", "NPT-5:45", 23),
    zone!("Dhaka / Almaty", "BST-6", 24),
    zone!("Yangon", "MMT-6:30", 26),
    zone!("Bangkok / Jakarta / Hanoi", "ICT-7", 28),
    zone!("China / Hong Kong / Taipei", "CST-8", 32),
    zone!("Singapore / Manila / Kuala Lumpur", "SGT-8", 32),
    zone!("Perth", "AWST-8", 32),
    zone!("Tokyo / Seoul", "JST-9", 36),
    zone!("Darwin", "ACST-9:30", 38),
    zone!("Adelaide", "ACST-9:30ACDT,M10.1.0,M4.1.0/3", 38),
    zone!("Brisbane / Guam", "AEST-10", 40),
    zone!("Sydney / Melbourne", "AEST-10AEDT,M10.1.0,M4.1.0/3", 40),
    zone!("Honiara / Noumea", "SBT-11", 44),
    zone!("Auckland", "NZST-12NZDT,M9.5.0,M4.1.0/3", 48),
    zone!("Fiji", "FJT-12", 48),
    zone!("Nuku'alofa", "TOT-13", 52),
    zone!("Kiritimati", "LINT-14", 56),
    zone!("UTC-12:00", "UTC12", -48),
    zone!("UTC-11:30", "UTC11:30", -46),
    zone!("UTC-11:00", "UTC11", -44),
    zone!("UTC-10:30", "UTC10:30", -42),
    zone!("UTC-10:00", "UTC10", -40),
    zone!("UTC-09:30", "UTC9:30", -38),
    zone!("UTC-09:00", "UTC9", -36),
    zone!("UTC-08:30", "UTC8:30", -34),
    zone!("UTC-08:00", "UTC8", -32),
    zone!("UTC-07:30", "UTC7:30", -30),
    zone!("UTC-07:00", "UTC7", -28),
    zone!("UTC-06:30", "UTC6:30", -26),
    zone!("UTC-06:00", "UTC6", -24),
    zone!("UTC-05:30", "UTC5:30", -22),
    zone!("UTC-05:00", "UTC5", -20),
    zone!("UTC-04:30", "UTC4:30", -18),
    zone!("UTC-04:00", "UTC4", -16),
    zone!("UTC-03:30", "UTC3:30", -14),
    zone!("UTC-03:00", "UTC3", -12),
    zone!("UTC-02:30", "UTC2:30", -10),
    zone!("UTC-02:00", "UTC2", -8),
    zone!("UTC-01:30", "UTC1:30", -6),
    zone!("UTC-01:00", "UTC1", -4),
    zone!("UTC-00:30", "UTC0:30", -2),
    zone!("UTC+00:30", "UTC-0:30", 2),
    zone!("UTC+01:00", "UTC-1", 4),
    zone!("UTC+01:30", "UTC-1:30", 6),
    zone!("UTC+02:00", "UTC-2", 8),
    zone!("UTC+02:30", "UTC-2:30", 10),
    zone!("UTC+03:00", "UTC-3", 12),
    zone!("UTC+03:30", "UTC-3:30", 14),
    zone!("UTC+04:00", "UTC-4", 16),
    zone!("UTC+04:30", "UTC-4:30", 18),
    zone!("UTC+05:00", "UTC-5", 20),
    zone!("UTC+05:30", "UTC-5:30", 22),
    zone!("UTC+05:45", "UTC-5:45", 23),
    zone!("UTC+06:00", "UTC-6", 24),
    zone!("UTC+06:30", "UTC-6:30", 26),
    zone!("UTC+07:00", "UTC-7", 28),
    zone!("UTC+07:30", "UTC-7:30", 30),
    zone!("UTC+08:00", "UTC-8", 32),
    zone!("UTC+08:30", "UTC-8:30", 34),
    zone!("UTC+08:45", "UTC-8:45", 35),
    zone!("UTC+09:00", "UTC-9", 36),
    zone!("UTC+09:30", "UTC-9:30", 38),
    zone!("UTC+10:00", "UTC-10", 40),
    zone!("UTC+10:30", "UTC-10:30", 42),
    zone!("UTC+11:00", "UTC-11", 44),
    zone!("UTC+11:30", "UTC-11:30", 46),
    zone!("UTC+12:00", "UTC-12", 48),
    zone!("UTC+12:30", "UTC-12:30", 50),
    zone!("UTC+12:45", "UTC-12:45", 51),
    zone!("UTC+13:00", "UTC-13", 52),
    zone!("UTC+13:30", "UTC-13:30", 54),
    zone!("UTC+14:00", "UTC-14", 56),
];
const UTC: u8 = 17;
pub const COUNT: u8 = TABLE.len() as u8;
const _: () = assert!(TABLE.len() < 255 && TABLE[UTC as usize].quarters == 0);

pub fn active(saved: u8, legacy: u8) -> u8 {
    if saved < COUNT {
        return saved;
    }
    if legacy > 104 || legacy == 48 {
        return UTC;
    }
    // Legacy values describe a wall offset. Prefer a fixed zone even if a
    // region has the same standard offset and might observe DST today.
    let mut first = None;
    for (index, zone) in TABLE.iter().enumerate() {
        if zone.quarters == i16::from(legacy) - 48 {
            if zone.text.starts_with(b"UTC") {
                return index as u8;
            }
            first.get_or_insert(index as u8);
        }
    }
    first.unwrap_or(UTC)
}

impl Zone {
    pub fn name(&self) -> &'static CStr {
        CStr::from_bytes_with_nul(&self.text[..self.rule_at as usize]).expect("zone name")
    }

    pub fn rule<'a>(&self, dst: u8, fixed: &'a mut [u8; 10]) -> &'a CStr {
        if dst == 0 {
            return CStr::from_bytes_with_nul(&self.text[self.rule_at as usize..])
                .expect("TZ rule");
        }
        // Forced DST uses an inverted POSIX sign even for zero.
        let q = self.quarters + if dst == 1 { 4 } else { 0 };
        let abs = q.unsigned_abs() as u8;
        let hours = abs / 4;
        let minutes = abs % 4 * 15;
        *fixed = *b"UTC-00:00\0";
        if q < 0 {
            fixed[3] = b'+';
        }
        let digit = if hours < 10 {
            4
        } else {
            fixed[4] = b'1';
            5
        };
        fixed[digit..][..5].copy_from_slice(&[
            b'0' + hours % 10,
            b':',
            b'0' + minutes / 10,
            b'0' + minutes % 10,
            0,
        ]);
        CStr::from_bytes_until_nul(fixed).expect("fixed offset")
    }
}
