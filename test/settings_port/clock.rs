#![forbid(unsafe_code)]
#[path = "../../rust/crates/xp-ui/src/settings/clock/zones.rs"]
mod zones;
use std::io::{self, Write};

fn main() -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout());
    for t in 0..=255 {
        for q in 0..=255 {
            out.write_all(&[zones::active(t, q)])?;
        }
    }
    for zone in zones::TABLE {
        out.write_all(zone.name().to_bytes())?;
        write!(out, "|{}", zone.quarters)?;
        for dst in 0..=255 {
            out.write_all(b"|")?;
            out.write_all(zone.rule(dst, &mut [0; 10]).to_bytes())?;
        }
        writeln!(out)?;
    }
    Ok(())
}
