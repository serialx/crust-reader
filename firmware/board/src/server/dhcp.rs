use super::{GATEWAY, Reply};

const LEASE_SECONDS: u32 = 120 * 60;
const COOKIE: [u8; 4] = [99, 130, 83, 99];

#[derive(Default)]
struct Options {
    message: u8,
    requested: Option<[u8; 4]>,
}

fn options(mut data: &[u8]) -> Option<Options> {
    let mut request = Options::default();
    while let Some((&tag, rest)) = data.split_first() {
        data = rest;
        match tag {
            0 => continue,
            255 => break,
            _ => {}
        }
        let (&length, bytes) = data.split_first()?;
        let (value, rest) = bytes.split_at_checked(length.into())?;
        data = rest;
        match tag {
            50 => request.requested = Some(value.try_into().ok()?),
            53 if value.len() == 1 => request.message = value[0],
            54 if value != GATEWAY => return None,
            _ => {}
        }
    }
    Some(request)
}

#[derive(Clone, Copy)]
struct Lease {
    client: [u8; 6],
    start: u32,
}

/// The AP accepts four associations. As in the product, retain eight
/// client leases so that reconnecting stations can keep their addresses.
#[derive(Default)]
pub struct Leases([Option<Lease>; 8]);

impl Leases {
    pub fn answer(&mut self, now_seconds: u32, packet: &[u8], out: &mut [u8]) -> Option<usize> {
        if packet.get(..3)? != [1, 1, 6] || packet.get(236..240)? != COOKIE || out.len() < 300 {
            return None;
        }
        let client = packet[28..34].try_into().ok()?;
        let opts = options(&packet[240..])?;
        for slot in &mut self.0 {
            if slot.is_some_and(|l| now_seconds.wrapping_sub(l.start) >= LEASE_SECONDS) {
                *slot = None;
            }
        }
        let known = self
            .0
            .iter()
            .position(|v| v.is_some_and(|l| l.client == client));
        if matches!(opts.message, 4 | 7) {
            self.0[known?] = None;
            return None;
        }
        let mut address = [0; 4];
        let kind = match opts.message {
            1 | 3 => {
                let index = known
                    .or_else(|| self.0.iter().position(Option::is_none))
                    .or_else(|| {
                        self.0
                            .iter()
                            .enumerate()
                            .max_by_key(|(_, l)| l.map(|v| now_seconds.wrapping_sub(v.start)))
                            .map(|(i, _)| i)
                    })?;
                address = GATEWAY;
                address[3] += 1 + index as u8;
                let desired = opts
                    .requested
                    .as_ref()
                    .map_or(&packet[12..16], |ip| ip.as_slice());
                if opts.message == 3 && desired != [0; 4] && desired != address {
                    address = [0; 4];
                    6
                } else {
                    self.0[index] = Some(Lease {
                        client,
                        start: now_seconds,
                    });
                    if opts.message == 1 { 2 } else { 5 }
                }
            }
            8 => 5,
            _ => return None,
        };
        out[..300].fill(0);
        out[..16].copy_from_slice(&packet[..16]);
        out[0] = 2;
        out[16..20].copy_from_slice(&address);
        out[28..34].copy_from_slice(&client);
        let mut reply = Reply {
            data: out,
            used: 236,
        };
        reply.put(&COOKIE)?;
        reply.put(&[53, 1, kind])?;
        if kind != 6 {
            reply.put(&[1, 4, 255, 255, 255, 0])?;
            if opts.message != 8 {
                reply.put(&[51, 4])?;
                reply.number(LEASE_SECONDS)?;
            }
        }
        reply.put(&[54, 4])?;
        reply.put(&GATEWAY)?;
        if kind != 6 {
            for tag in [3, 6] {
                reply.put(&[tag, 4])?;
                reply.put(&GATEWAY)?;
            }
            reply.put(&[
                28, 4, 192, 168, 4, 255, 26, 2, 5, 220, 31, 1, 0, 43, 6, 1, 4, 0, 0, 0, 2,
            ])?;
        }
        reply.put(&[255])?;
        Some(300)
    }
}
