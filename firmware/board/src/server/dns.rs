use super::{GATEWAY, Reply};

const NAME: &[u8] = b"\x0acrosspoint\x05local\0";

fn word(packet: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(packet.get(at..at + 2)?.try_into().ok()?))
}

// Walk wire labels without constructing a string. Only backwards pointers
// are allowed. The hop bound also covers pointers into an earlier label.
fn question(packet: &[u8], mut pos: usize, compressed: bool) -> Option<(usize, bool)> {
    let mut end = None;
    let mut len = 0;
    let mut matches = true;
    for _ in 0..128 {
        let n = *packet.get(pos)? as usize;
        if n >= 192 && compressed {
            let next = (word(packet, pos)? & 0x3fff) as usize;
            if !(12..pos).contains(&next) {
                return None;
            }
            end.get_or_insert(pos + 2);
            pos = next;
            continue;
        }
        if n > 63 || len + n + 1 > 255 {
            return None;
        }
        let label = packet.get(pos..pos + n + 1)?;
        matches &= NAME
            .get(len..len + n + 1)
            .is_some_and(|s| s.eq_ignore_ascii_case(label));
        len += n + 1;
        pos += n + 1;
        if n == 0 {
            return Some((end.unwrap_or(pos), matches && len == NAME.len()));
        }
    }
    None
}

fn record(reply: &mut Reply<'_>, address: [u8; 4], ttl: u32, class: u16) -> Option<()> {
    reply.word(1)?;
    reply.word(class)?;
    reply.number(ttl)?;
    reply.word(4)?;
    reply.put(&address)
}

/// Match the Arduino wildcard responder, including the short-lived SOA
/// for AAAA and other types, and stripping the optional EDNS section.
pub fn captive(packet: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut reply = Reply { data: out, used: 0 };
    reply.put(packet.get(..12)?)?;
    if packet[2] & 0x80 != 0 {
        return None;
    }
    reply.data[2] |= 0x80;
    reply.data[10..12].fill(0);
    if packet[2] & 0x78 != 0 || packet[4..10] != [0, 1, 0, 0, 0, 0] {
        reply.data[3] &= 0xf0;
        reply.data[4..6].fill(0);
        return Some(reply.used);
    }
    let (pos, _) = question(packet, 12, false)?;
    reply.put(packet.get(12..pos + 4)?)?;
    reply.word(0xc00c)?;
    if matches!(word(packet, pos)?, 1 | 255) {
        reply.data[7] = 1;
        record(&mut reply, GATEWAY, 60, 1)?;
    } else {
        reply.data[9] = 1;
        reply.word(6)?;
        reply.word(1)?;
        reply.number(5)?;
        let names = b"\x02ns\x05local\0\x05esp32\x05local\0";
        reply.word(names.len() as u16 + 20)?;
        reply.put(names)?;
        for n in [2025052900, 100000, 10000, 1000000, 5] {
            reply.number(n)?;
        }
    }
    Some(reply.used)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Sender,
    Group,
}

/// Answer A and ANY for the product's one mDNS host name. A legacy
/// unicast querier expects its ID and question echoed back.
pub fn mdns(
    packet: &[u8],
    port: u16,
    address: [u8; 4],
    out: &mut [u8],
) -> Option<(usize, Destination)> {
    if word(packet, 2)? & 0xf800 != 0 {
        return None;
    }
    let mut pos = 12;
    let legacy = port != 5353;
    for _ in 0..word(packet, 4)? {
        let (next, ours) = question(packet, pos, true)?;
        let kind = word(packet, next)?;
        let class = word(packet, next + 2)?;
        pos = next + 4;
        if !ours || !matches!(kind, 1 | 255) || !matches!(class & 0x7fff, 1 | 255) {
            continue;
        }
        let mut reply = Reply { data: out, used: 0 };
        reply.word(if legacy { word(packet, 0)? } else { 0 })?;
        reply.word(0x8400)?;
        reply.word(legacy.into())?;
        reply.word(1)?;
        reply.number(0)?;
        reply.put(NAME)?;
        if legacy {
            reply.word(kind)?;
            reply.word(class)?;
            reply.word(0xc00c)?;
            record(&mut reply, address, 10, 1)?;
        } else {
            record(&mut reply, address, 120, 0x8001)?;
        }
        let to = if legacy || class & 0x8000 != 0 {
            Destination::Sender
        } else {
            Destination::Group
        };
        return Some((reply.used, to));
    }
    None
}
