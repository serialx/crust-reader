// SAFETY(unsafe_code): The host recorder passes null to Uc8253::new to use static LUTs, so no custom config must stay valid.
// Host proof for the stock X3 boot frame. Emit one length-prefixed record
// of (D/C, byte) pairs per CS interval for panel.py. No QEMU or device SDK.
use std::io::{self, Read, Write};
use xp_display::{constants::OP_DISPLAY, Bus, Panel, Request, RowOrder, Uc8253};

#[derive(Default)]
struct Recorder {
    current: Option<Vec<u8>>,
    clock: u32,
}
impl Bus for Recorder {
    fn cmd(&mut self, c: u8) {
        self.cmd_data(c, &[]);
    }
    fn data8(&mut self, v: u8) {
        self.data_span(&[v]);
    }
    fn data_span(&mut self, data: &[u8]) {
        self.txn_begin();
        self.txn_write(data);
        self.txn_end();
    }
    fn cmd_data(&mut self, c: u8, data: &[u8]) {
        self.txn_begin();
        self.txn_cmd(c);
        self.txn_write(data);
        self.txn_end();
    }
    fn txn_begin(&mut self) {
        assert!(self.current.replace(Vec::new()).is_none());
    }
    fn txn_cmd(&mut self, v: u8) {
        self.current.as_mut().unwrap().extend([0, v]);
    }
    fn txn_data(&mut self, v: u8) {
        self.current.as_mut().unwrap().extend([1, v]);
    }
    fn txn_write(&mut self, data: &[u8]) {
        for &v in data {
            self.txn_data(v);
        }
    }
    fn txn_end(&mut self) {
        let bytes = self.current.take().unwrap();
        let mut out = io::stdout().lock();
        out.write_all(&(bytes.len() as u32).to_le_bytes()).unwrap();
        out.write_all(&bytes).unwrap();
    }
    fn plane(&mut self, c: u8, data: &[u8], stride: u16, order: RowOrder) -> Result<(), u32> {
        self.cmd(c);
        self.txn_begin();
        let rows = data.chunks_exact(stride.into());
        assert!(rows.remainder().is_empty());
        match order {
            RowOrder::Forward => self.txn_write(data),
            RowOrder::Reverse => {
                for row in rows.rev() {
                    self.txn_write(row);
                }
            }
        }
        self.txn_end();
        Ok(())
    }
    fn clock_ms(&mut self) -> u32 {
        self.clock
    }
    fn delay_ms(&mut self, n: u32) {
        self.clock += n;
    }
    fn busy_level(&mut self) -> u8 {
        1
    }
    fn reset(&mut self, _: u16) {}
    fn reset_level(&mut self, _: u8) {}
    fn busy_wait(&mut self, _: u32, _: u32) {}
    fn refresh_wait(&mut self, _: u32) {}
    fn delay_us(&mut self, _: u32) {}
    fn probe(&mut self, _: u32, _: u32) -> u32 {
        panic!("unexpected probe")
    }
}

// Consume the shipping XpDisplayBus callbacks without turning them into a
// second implementation of the wire protocol. The reset marker is out of band.
fn replay(mut input: &[u8]) {
    fn take<const N: usize>(input: &mut &[u8]) -> [u8; N] {
        let mut buf = [0; N];
        input.read_exact(&mut buf).unwrap();
        buf
    }
    let mut bus = Recorder::default();
    assert_eq!(take(&mut input), [b'R']);
    io::stdout().write_all(b"RESET\n").unwrap();
    while !input.is_empty() {
        match take::<1>(&mut input)[0] {
            b'g' => {
                bus.txn_begin();
                bus.txn_end();
            }
            b'r' => bus.reset(take::<1>(&mut input)[0].into()),
            b'c' => bus.cmd(take::<1>(&mut input)[0]),
            b'd' => bus.data8(take::<1>(&mut input)[0]),
            b'C' => {
                let [cmd] = take(&mut input);
                let len = u16::from_le_bytes(take(&mut input));
                let (bytes, tail) = input.split_at(len.into());
                bus.cmd_data(cmd, bytes);
                input = tail;
            }
            b'[' => bus.txn_begin(),
            b'w' => {
                let len = u16::from_le_bytes(take(&mut input));
                let (bytes, tail) = input.split_at(len.into());
                bus.txn_write(bytes);
                input = tail;
            }
            b']' => bus.txn_end(),
            code => panic!("unexpected panel event {code}"),
        }
    }
    assert!(bus.current.is_none());
}

fn main() {
    if let Some(path) = std::env::args_os().nth(1) {
        return replay(&std::fs::read(path).unwrap());
    }
    let mut frame = Vec::new();
    io::stdin().read_to_end(&mut frame).unwrap();
    assert_eq!(frame.len(), 99 * 528);
    let mut bus = Recorder::default();
    // SAFETY: null selects the controller's own static LUTs.
    let mut panel = unsafe { Uc8253::new(792, 528, std::ptr::null()).unwrap() };
    panel.begin(&mut bus);
    panel
        .execute(
            &mut bus,
            Request {
                operation: OP_DISPLAY,
                mode: 2, // SDK fast request
                data: Some(&frame),
                ..Request::default()
            },
        )
        .unwrap();
    assert!(bus.current.is_none());
}
