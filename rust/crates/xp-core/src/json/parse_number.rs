#![forbid(unsafe_code)]
// ArduinoJson 7.4.2 parseNumber/FloatTraits algorithm, adapted to Rust.
// Copyright (c) 2014-2025, Benoit BLANCHON. See ARDUINOJSON-LICENSE.txt.

pub enum Number {
    Unsigned(u64),
    Signed(i64),
    Float(f32),
    Double(f64),
}
impl Number {
    pub fn percentage(&self) -> f32 {
        match *self {
            Self::Unsigned(n) => n as f32,
            Self::Signed(n) => n as f32,
            Self::Float(n) => n,
            Self::Double(n) => n as f32,
        }
    }
    pub fn unsigned(&self, maximum: u32) -> u32 {
        let n = match *self {
            Self::Unsigned(n) => n,
            Self::Signed(n) if n >= 0 => n as u64,
            _ => return 0,
        };
        if n <= u64::from(maximum) {
            n as u32
        } else {
            0
        }
    }
}

pub fn parse(bytes: impl Iterator<Item = u8>) -> Option<Number> {
    let mut bytes = bytes.peekable();
    let negative = bytes.peek() == Some(&b'-');
    if matches!(bytes.peek(), Some(b'-' | b'+')) {
        bytes.next();
    }
    if !bytes
        .peek()
        .is_some_and(|b| b.is_ascii_digit() || *b == b'.')
    {
        return None;
    }
    let mut mantissa = 0u64;
    let mut offset = 0i64;
    while bytes.peek().is_some_and(u8::is_ascii_digit) {
        let digit = u64::from(*bytes.peek()? - b'0');
        if mantissa > u64::MAX / 10 {
            break;
        }
        mantissa *= 10;
        if mantissa > u64::MAX - digit {
            break;
        }
        mantissa += digit;
        bytes.next();
    }
    if bytes.peek().is_none() {
        if !negative {
            return Some(Number::Unsigned(mantissa));
        }
        if mantissa <= 1 << 63 {
            return Some(Number::Signed((mantissa as i64).wrapping_neg()));
        }
    }
    const MAX_MANTISSA: u64 = (1 << 52) - 1;
    while mantissa > MAX_MANTISSA {
        mantissa /= 10;
        offset += 1;
    }
    while bytes.peek().is_some_and(u8::is_ascii_digit) {
        offset += 1;
        bytes.next();
    }
    if bytes.peek() == Some(&b'.') {
        bytes.next();
        while bytes.peek().is_some_and(u8::is_ascii_digit) {
            if mantissa < MAX_MANTISSA / 10 {
                mantissa = mantissa * 10 + u64::from(*bytes.peek()? - b'0');
                offset -= 1;
            }
            bytes.next();
        }
    }
    let mut exponent = 0i64;
    if matches!(bytes.peek(), Some(b'e' | b'E')) {
        bytes.next();
        let negative_exponent = bytes.peek() == Some(&b'-');
        if matches!(bytes.peek(), Some(b'-' | b'+')) {
            bytes.next();
        }
        while bytes.peek().is_some_and(u8::is_ascii_digit) {
            exponent = exponent * 10 + i64::from(*bytes.peek()? - b'0');
            if exponent + offset > 308 {
                let n = if negative_exponent {
                    0.0
                } else {
                    f64::INFINITY
                };
                return Some(Number::Double(if negative { -n } else { n }));
            }
            bytes.next();
        }
        if negative_exponent {
            exponent = -exponent;
        }
    }
    exponent += offset;
    if bytes.peek().is_some() {
        return None;
    }
    // A valid long token may exceed the range of either power table.
    if exponent > 308 || exponent < -340 {
        let value = if exponent > 308 && mantissa != 0 {
            f64::INFINITY
        } else {
            0.0
        };
        return Some(Number::Double(if negative { -value } else { value }));
    }
    if !(-38..=38).contains(&exponent) || mantissa > (1 << 23) - 1 {
        const POSITIVE: [f64; 9] = [1e1, 1e2, 1e4, 1e8, 1e16, 1e32, 1e64, 1e128, 1e256];
        const NEGATIVE: [f64; 9] = [1e-1, 1e-2, 1e-4, 1e-8, 1e-16, 1e-32, 1e-64, 1e-128, 1e-256];
        let powers = if exponent > 0 { &POSITIVE } else { &NEGATIVE };
        let mut value = mantissa as f64;
        let mut power = exponent.unsigned_abs();
        for factor in powers {
            if power & 1 != 0 {
                value *= factor;
            }
            power >>= 1;
        }
        Some(Number::Double(if negative { -value } else { value }))
    } else {
        const POSITIVE: [f32; 6] = [1e1, 1e2, 1e4, 1e8, 1e16, 1e32];
        const NEGATIVE: [f32; 6] = [1e-1, 1e-2, 1e-4, 1e-8, 1e-16, 1e-32];
        let powers = if exponent > 0 { &POSITIVE } else { &NEGATIVE };
        let mut value = mantissa as f32;
        let mut power = exponent.unsigned_abs();
        for factor in powers {
            if power & 1 != 0 {
                value *= factor;
            }
            power >>= 1;
        }
        Some(Number::Float(if negative { -value } else { value }))
    }
}
