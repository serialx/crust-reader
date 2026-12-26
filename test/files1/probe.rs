// SAFETY(unsafe_code): The probe links the two card owners to tracing C++ HAL functions.
// The driver links the actual storage owner and both acquisition policies.
#![allow(dead_code, unused_imports)]
mod library {
    // Only the Library summary declaration takes a pointer to this opaque type.
    pub mod builder {
        pub enum Stats {}
    }
    pub mod card;
}
mod app {
    pub mod stable_owner;
    pub mod files {
        use super::stable_owner::allocate;
        pub mod device;
        pub mod storage;
        use storage::{File, Storage};

        pub fn scan(i: i32) {
            let card = &device::Card::default();
            let probe = card.open(b"/");
            let mut scratch = [0; 500];
            let rows = storage::Rows::scan(&card, b"/deep\0", i == 7, &mut scratch);
            println!(
                "rows {:?}",
                rows.map(|r| (0..r.len())
                    .map(|j| r.get(j).unwrap().to_vec())
                    .collect::<Vec<_>>())
            );
            if let Some(mut root) = probe {
                let one = root.next().unwrap();
                let two = root.next().unwrap();
                assert!(root.next().is_none());
                drop(one);
                assert!(root.next().is_some());
                drop(two);
            }
            card.rmdir(b"/old\0");
        }
        pub fn sort(lines: &[std::ffi::CString]) {
            storage::check(&&device::Card::default(), lines)
        }
    }
}

fn main() {
    use std::io::BufRead;
    for i in 0..8 {
        scenario(i);
        app::files::scan(i);
        let card = library::card::Card::<2>::new();
        let dir = card.open(c"/books");
        if dir.valid() {
            dir.rewind();
            let f = dir.next();
            assert!(!dir.next().valid());
            f.name(&mut [0; 512]);
            println!("{} {} {}", f.directory(), f.size(), f.time());
            drop(f);
            let mut read = card.read_open(b"/.crosspoint/library.idx\0");
            println!("read {} {}", read.at(0, &mut [0; 64]), read.close());
            println!("remove {}", card.remove(b"/.crosspoint/library.stage\0"));
        }
    }
    scenario(8);
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let names: Vec<_> = line
            .split_whitespace()
            .map(|s| std::ffi::CString::new(s).unwrap())
            .collect();
        app::files::sort(&names);
    }
    assert!(heapCases() != 0);
}
