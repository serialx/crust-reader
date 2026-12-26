#![forbid(unsafe_code)]
#[path = "../../../rust/crates/xp-ffi/src/app/home_platform/operations.rs"]
mod operations;
use operations::Index;
use std::io::BufRead;

struct File(u8, String);
impl Index for File {
    fn is_open(&mut self) -> bool {
        self.1.push('o');
        self.0 != 1
    }
    fn seek(&mut self, _: u32) -> bool {
        self.1.push('s');
        self.0 != 2
    }
    fn read(&mut self, bytes: &mut [u8]) -> i32 {
        self.1.push('r');
        match self.0 {
            3 => -1,
            4 => bytes.len() as i32 - 1,
            _ => bytes.len() as i32,
        }
    }
    fn size(&mut self) -> u64 {
        self.1.push('z');
        12345678901
    }
}
fn main() {
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut fields = line.split_whitespace().map(|s| s.parse::<i16>().unwrap());
        let [x, y, w, h, paint, fault] = std::array::from_fn(|_| fields.next().unwrap());
        let mut file = File(fault as u8, String::new());
        let size = file.header(&mut [0; 64]);
        let ok = file.row(w as u32, &mut [0; 64][..paint as usize % 65]);
        print!("{size} {} {} ", u8::from(ok), file.1);
        let (xs, ys, ink) = operations::ribbon(x, y, w, h, paint as u8);
        for (x, y) in xs.into_iter().zip(ys) {
            print!("{x} {y} ");
        }
        println!("{}", u8::from(ink));
    }
}
