use std::cell::{Cell, RefCell};
use wire::session::*;
struct Pipe {
    blocked: usize,
    data: Vec<u8>,
    pos: usize,
    split: usize,
    pause: u32,
    quota: usize,
    mode: char,
    out: Vec<u8>,
    open: bool,
    accepted: bool,
}
impl Pipe {
    fn connected(&self) -> bool {
        self.open && !(self.mode == 'D' && self.pos >= self.split)
    }
    fn available(&self, now: u32) -> usize {
        if !self.connected() {
            return 0;
        }
        if self.pos < self.split {
            return self.split - self.pos;
        }
        if now < self.pause {
            return 0;
        }
        self.data.len() - self.pos
    }
}
struct Script {
    cancelled: Cell<bool>,
    time: Cell<u32>,
    pipes: Vec<RefCell<Pipe>>,
    discovery: Cell<bool>,
    reply: RefCell<Vec<u8>>,
}
impl Clock for Script {
    fn now(&self) -> u32 {
        self.time.get()
    }
    fn delay(&self, ms: u32) {
        self.time.set(self.now().wrapping_add(ms))
    }
    fn yield_task(&self) {}
}
impl Sockets for Script {
    type Handle = i32;
    type Peer = u16;
    fn readable(&self, f: i32) -> Io<bool> {
        Ok(self.available(f)? > 0)
    }
    fn shutdown(&self, _: i32) -> Io<()> {
        Ok(())
    }
    fn listen(&self, p: u16) -> Io<i32> {
        Ok(p.into())
    }
    fn accept(&self, l: i32, tcp: bool) -> Io<i32> {
        assert_eq!(tcp, l == 80);
        for (i, p) in self.pipes.iter().enumerate() {
            let mut p = p.borrow_mut();
            if (i == 0) == tcp && p.open && !p.accepted {
                p.accepted = true;
                return Ok(i as i32);
            }
        }
        Err(Fault::Again)
    }
    fn no_delay(&self, _: i32) -> Io<()> {
        Ok(())
    }
    fn connected(&self, f: i32) -> bool {
        !(f == 0 && self.cancelled.get()) && self.pipes[f as usize].borrow().connected()
    }
    fn available(&self, f: i32) -> Io<usize> {
        Ok(self.pipes[f as usize].borrow().available(self.now()))
    }
    fn receive(&self, f: i32, b: &mut [u8]) -> Io<usize> {
        let mut p = self.pipes[f as usize].borrow_mut();
        if !p.connected() {
            return Err(Fault::Disconnected);
        }
        let n = b.len().min(p.available(self.now()));
        if n == 0 {
            return Err(Fault::Again);
        }
        b[..n].copy_from_slice(&p.data[p.pos..p.pos + n]);
        p.pos += n;
        Ok(n)
    }
    fn send(&self, f: i32, b: &[u8]) -> Io<usize> {
        let mut p = self.pipes[f as usize].borrow_mut();
        if !p.connected() {
            return Err(Fault::Disconnected);
        }
        if p.quota == 0 {
            match p.mode {
                'S' => p.quota = usize::MAX,
                'B' => {
                    p.blocked += 1;
                    if p.blocked == 1000 {
                        p.quota = usize::MAX
                    }
                    return Err(Fault::Again);
                }
                'E' => {
                    p.open = false;
                    return Err(Fault::Disconnected);
                }
                _ => return Err(Fault::Again),
            }
        }
        let n = b.len().min(p.quota);
        p.out.extend_from_slice(&b[..n]);
        p.quota -= n;
        Ok(n)
    }
    fn close(&self, f: i32) {
        if let Some(p) = self.pipes.get(f as usize) {
            p.borrow_mut().open = false
        }
    }
    fn udp(&self, p: u16) -> Io<i32> {
        assert_eq!(p, 8134);
        Ok(90)
    }
    fn receive_from(&self, _: i32, b: &mut [u8], peer: &mut u16) -> Io<usize> {
        if !self.discovery.replace(false) {
            return Err(Fault::Again);
        }
        b[..5].copy_from_slice(b"hello");
        *peer = 12;
        Ok(5)
    }
    fn send_to(&self, _: i32, b: &[u8], peer: &u16) -> Io<usize> {
        assert_eq!(*peer, 12);
        self.reply.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
}

struct App<'a> {
    cancel: Option<&'a Cell<bool>>,
    http: Recorder<'a>,
    id: usize,
    active: bool,
}
impl Handler for App<'_> {
    fn data(&mut self, r: &Request, p: Option<&Part<'_>>, s: Stage, n: usize, b: &[u8]) {
        self.http.data(r, p, s, n, b);
        if matches!(s, Stage::Write) {
            if let Some(c) = self.cancel {
                c.set(true)
            }
        }
    }
    fn handle(&mut self, _: &Request) {
        unreachable!()
    }
}
impl Events for App<'_> {
    fn digest(&self, key: &[u8], guid: &[u8]) -> [u8; 20] {
        Callback {
            calls: &mut String::new(),
            id: self.id,
        }
        .digest(key, guid)
    }
    fn event(&mut self, e: Event, b: &[u8], out: &mut impl Output) -> Result<()> {
        Callback {
            calls: &mut self.http.calls,
            id: self.id,
        }
        .event(e, b, out)
    }
}
impl Service for App<'_> {
    fn select_client(&mut self, id: usize) {
        self.id = id
    }
    fn dispatch(&mut self, r: Request, ap: bool, out: &mut impl Output) -> Result<()> {
        self.http.ap = ap;
        self.http.route(&r);
        Recorder::respond(self.http.commands, out, r.minor)
    }
    fn active(&self) -> bool {
        self.active
    }
    fn file_open(&self) -> bool {
        self.active
    }
    fn abort(&mut self) {
        self.http.calls.push_str("abort;");
        self.active = false
    }
    fn hostname(&self) -> &[u8] {
        b""
    }
    fn failure(&mut self, _: Error) {}
}

fn main() {
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut w = line.split(' ');
        let action = w.next().unwrap().chars().next().unwrap();
        let split: usize = w.next().unwrap().parse().unwrap();
        let quota: usize = w.next().unwrap().parse().unwrap();
        let pause: u32 = w.next().unwrap().parse().unwrap();
        let mode = w.next().unwrap().chars().next().unwrap();
        let count: usize = w.next().unwrap().parse().unwrap();
        let http = unhex(w.next().unwrap());
        let ws = unhex(w.next().unwrap());
        let commands = w.next().unwrap_or("");
        let mut app = App {
            cancel: None,
            http: Recorder {
                ap: false,
                calls: String::new(),
                commands,
                out: Socket {
                    data: vec![],
                    quota: 0,
                },
            },
            id: 0,
            active: false,
        };
        let io = Script {
            cancelled: Cell::new(false),
            time: Cell::new(0),
            discovery: Cell::new(count > 1),
            reply: Default::default(),
            pipes: (0..=count)
                .map(|i| {
                    let data = if i == 0 { http.clone() } else { ws.clone() };
                    let open = !data.is_empty();
                    let split = split.min(data.len());
                    RefCell::new(Pipe {
                        blocked: 0,
                        data,
                        split,
                        pos: 0,
                        pause,
                        quota,
                        mode,
                        out: vec![],
                        open,
                        accepted: false,
                    })
                })
                .collect(),
        };
        if action == 'C' {
            app.cancel = Some(&io.cancelled)
        }
        let mut s = Session::default();
        s.start(&io, action == 'A').unwrap();
        let mut trace = String::new();
        for step in 0..if count == 0 { 3 } else { 12 } {
            if step == 1 && split == 0 {
                io.time.set(5000)
            }
            if step == 2 && split == 0 {
                io.time.set(5001)
            }
            if step == 10 {
                match action {
                    // Connect at tick six. Step ten also advances the clock one tick.
                    'I' => io.delay(120000 - 5),
                    'J' => io.delay(120001 - 5),
                    'T' => {
                        app.active = true;
                        s.stop(&io, &mut app)
                    }
                    'R' | 'U' => {
                        app.active = action == 'U';
                        s.suspend(&io, &mut app);
                        s.resume(&io).unwrap();
                    }
                    _ => {}
                }
            }
            s.pump(&io, &mut app);
            write!(trace, "{}:{}:", io.now(), app.http.calls.len()).unwrap();
            for p in &io.pipes {
                let p = p.borrow();
                write!(trace, "{}-{},", p.connected() as u8, p.out.len()).unwrap()
            }
            if count == 0 && !io.pipes[0].borrow().open {
                break;
            }
        }
        print!("{}|{}|{}", app.http.calls, trace, hex(&io.reply.borrow()));
        for p in &io.pipes {
            print!("|{}", hex(&p.borrow().out))
        }
        println!();
        s.stop(&io, &mut app);
    }
}
