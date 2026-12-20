//! The host oracle supplies the same response operations to both writers.
//! Compare request and upload events separately, including the complete argument view.
#[cfg(session)]
use xp_core::web_wire as wire;
#[cfg(not(session))]
#[path = "../../rust/crates/xp-core/tests/web_wire/mod.rs"]
mod wire;
use std::{fmt::Write, io::BufRead};
use wire::{websocket::*, *};

fn hex(data: &[u8]) -> String {
    data.iter().fold(String::new(), |mut s, b| {
        write!(s, "{b:02x}").unwrap();
        s
    })
}
fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

struct Reader {
    data: Vec<u8>,
    split: usize,
    pos: usize,
    delay: u32,
}
impl Input for Reader {
    fn batch(&mut self) -> &[u8] {
        if self.pos < self.split {
            &self.data[self.pos..self.split]
        } else if self.delay > WAIT_MS {
            &[]
        } else {
            &self.data[self.pos..]
        }
    }
    fn consume(&mut self, n: usize) {
        self.pos += n
    }
    fn connected(&self) -> bool {
        true
    }
}
struct Socket {
    data: Vec<u8>,
    quota: usize,
}
impl Output for Socket {
    fn write(&mut self, b: &[u8]) -> Result<()> {
        let n = self.quota.min(b.len());
        self.data.extend_from_slice(&b[..n]);
        self.quota -= n;
        if n < b.len() {
            Err(Error::Stalled)
        } else {
            Ok(())
        }
    }
}
struct Recorder<'a> {
    ap: bool,
    calls: String,
    commands: &'a str,
    out: Socket,
}
impl Recorder<'_> {
    fn snapshot(&mut self, r: &Request) {
        write!(
            self.calls,
            "Q{}:{}:{}:{}:{}",
            hex(&r.method),
            hex(&r.path),
            r.minor,
            r.length,
            hex(&r.host)
        )
        .unwrap();
        for field in &r.headers {
            write!(self.calls, ":{}", hex(field)).unwrap()
        }
        for (k, v) in &r.args {
            write!(self.calls, ":{}={}", hex(k), hex(v)).unwrap()
        }
        self.calls.push(';');
    }
    fn respond(commands: &str, out: &mut impl Output, minor: u8) -> Result<()> {
        let mut headers = vec![];
        let mut plan = commands.split_terminator(';');
        while let Some(cmd) = plan.next() {
            if let Some(field) = cmd.strip_prefix('H') {
                let (k, v) = field.split_once(':').unwrap();
                headers.push((unhex(k), unhex(v)));
                continue;
            }
            let mut values = cmd.strip_prefix('S').unwrap().split(':');
            let code = values.next().unwrap().parse().unwrap();
            let mime = unhex(values.next().unwrap());
            let len = values.next().unwrap().parse().ok();
            let fields: Vec<_> = headers
                .iter()
                .map(|(k, v)| (k.as_slice(), v.as_slice()))
                .collect();
            let mut writer = response::Writer::start(out, minor, code, &mime, &fields, len)?;
            for body in plan {
                writer.content(&unhex(body.strip_prefix('B').unwrap()))?
            }
            return writer.finish();
        }
        Ok(())
    }
}
impl Handler for Recorder<'_> {
    fn data(
        &mut self,
        r: &Request,
        part: Option<&Part<'_>>,
        stage: Stage,
        total: usize,
        chunk: &[u8],
    ) {
        self.snapshot(r);
        write!(
            self.calls,
            "{}{}:{total}:{}",
            if part.is_some() { "U" } else { "R" },
            stage as u8,
            hex(chunk)
        )
        .unwrap();
        if let Some(p) = part {
            write!(
                self.calls,
                ":{}:{}:{}",
                hex(p.name),
                hex(p.filename),
                hex(p.mime)
            )
            .unwrap()
        }
        self.calls.push(';')
    }
    #[cfg(not(session))]
    fn handle(&mut self, r: &Request) {
        self.route(r);
        if let Err(e) = Self::respond(self.commands, &mut self.out, r.minor) {
            assert_eq!(e, Error::Stalled)
        }
    }
}
impl Recorder<'_> {
    fn route(&mut self, r: &Request) {
        self.snapshot(r);
        if r.redirect(self.ap) {
            self.calls.push_str("redirect;")
        } else {
            match r.route {
                Route::Application(name) => write!(self.calls, "A{name:?};").unwrap(),
                Route::Dav(id) => write!(self.calls, "D{};", id as u8).unwrap(),
                Route::Fallback => self.calls.push_str("F;"),
            }
        }
    }
}
extern "C" {
    fn digest(key: *const u8, n: usize, guid: *const u8, len: usize, out: *mut u8);
}
struct Callback<'a> {
    calls: &'a mut String,
    id: usize,
}
impl Events for Callback<'_> {
    fn digest(&self, key: &[u8], guid: &[u8]) -> [u8; 20] {
        let mut hash = [0; 20];
        // Both input slices are live until return. digest.c writes exactly 20 bytes.
        unsafe {
            digest(
                key.as_ptr(),
                key.len(),
                guid.as_ptr(),
                guid.len(),
                hash.as_mut_ptr(),
            )
        }
        hash
    }
    fn event(&mut self, event: Event, bytes: &[u8], out: &mut impl Output) -> Result<()> {
        write!(
            self.calls,
            "{}:{}:{};",
            self.id,
            event as usize + 1,
            hex(bytes)
        )
        .unwrap();
        if event == Event::Binary {
            text(out, b"PROGRESS:3:3")?
        }
        Ok(())
    }
}

#[cfg(session)]
include!("session_driver.rs");
#[cfg(not(session))]
fn main() {
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut words = line.split(' ');
        let mode = words.next().unwrap();
        let ap = mode == "H" && words.next() == Some("1");
        let a: usize = words.next().unwrap().parse().unwrap();
        let b: usize = words.next().unwrap().parse().unwrap();
        let delay: u32 = words.next().unwrap().parse().unwrap();
        let data = unhex(words.next().unwrap());
        if mode == "H" {
            let mut input = Reader {
                data,
                split: a,
                pos: 0,
                delay,
            };
            let mut handler = Recorder {
                ap,
                calls: String::new(),
                commands: words.next().unwrap_or(""),
                out: Socket {
                    data: vec![],
                    quota: b,
                },
            };
            let ready = a != 0;
            let mut result = pump(&mut input, &mut handler, 0, ready);
            if result == Disposition::Wait {
                result = pump(&mut input, &mut handler, WAIT_MS + 1, delay <= WAIT_MS + 1);
            }
            if result == Disposition::Close(Err(Error::BadUpload)) {
                let _ = handler.out.write(response::BAD_UPLOAD);
            }
            println!(
                "{}|{}{}",
                handler.calls,
                u8::from(result == Disposition::Wait),
                hex(&handler.out.data)
            );
        } else {
            let mut clients: [Client; CLIENTS] = Default::default();
            let mut sockets: Vec<_> = (0..a)
                .map(|_| {
                    admit(&mut clients, 1);
                    (
                        Reader {
                            data: data.clone(),
                            split: b,
                            pos: 0,
                            delay: 0,
                        },
                        Socket {
                            data: vec![],
                            quota: usize::MAX,
                        },
                    )
                })
                .collect();
            let mut calls = String::new();
            loop {
                let mut busy = false;
                for (id, (client, (input, out))) in clients.iter_mut().zip(&mut sockets).enumerate()
                {
                    if client.active() && !input.batch().is_empty() {
                        client
                            .pump(
                                1,
                                true,
                                input,
                                out,
                                &mut Callback {
                                    calls: &mut calls,
                                    id,
                                },
                            )
                            .unwrap();
                        busy = true;
                    }
                }
                if !busy {
                    break;
                }
            }
            for (id, (client, (input, out))) in clients.iter_mut().zip(&mut sockets).enumerate() {
                client
                    .pump(
                        1 + delay,
                        false,
                        input,
                        out,
                        &mut Callback {
                            calls: &mut calls,
                            id,
                        },
                    )
                    .unwrap();
            }
            print!("{calls}");
            for (id, (_, out)) in sockets.iter().enumerate() {
                print!(
                    "|{}{}",
                    usize::from(clients.get(id).is_some_and(Client::active)),
                    hex(&out.data)
                )
            }
            println!()
        }
    }
}
