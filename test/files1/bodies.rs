// SAFETY(unsafe_code): Pointer-free test calls run on an exclusive temporary card image.
#![allow(dead_code, unused_imports)]
mod library {
    pub mod builder {
        pub enum Stats {}
    }
    pub mod cache;
    pub mod card;
}
mod app {
    pub mod stable_owner;
    pub mod files {
        use super::stable_owner::allocate;
        pub mod device;
        pub mod storage;
    }
}
use app::files::storage::Rows;
use library::{cache, card};

unsafe extern "C" {
    safe fn prepare();
    safe fn verifyFolders();
    safe fn faults(seek: bool);
}

fn main() {
    prepare();
    let pool = card::FilesPool::default();
    let path = c"/.crosspoint";
    assert!(pool.open(c"/absent").is_none());
    {
        let mut a = pool.open(path).unwrap();
        let mut b = pool.open(path).unwrap();
        let child = a.next().unwrap();
        assert!(b.next().is_none());
        drop(child);
        assert!(b.next().is_some());
    }
    let index = card::Card::<10>::new();
    assert!(!index.open(c"/absent").valid());
    assert!(index.open(path).close());
    assert!(!card::show_hidden());
    assert!(card::less(c"2.txt", c"10.txt"));
    for seek in [false, true] {
        faults(seek);
        // Both seed names end in .json. Neither is a listed book.
        let rows = Rows::scan(&&pool, path, false, &mut [0; 500]).unwrap();
        assert_eq!(rows.len(), 0);
    }
    assert!(card::exists(c"/.crosspoint/settings.json"));
    assert!(!card::rmdir(path));
    assert!(!cache::remove_tree(c"/.crosspoint/state.json"));
    assert!(!index.rename(b"/absent\0", b"/other\0"));
    assert!(!card::remove(c"/absent"));
    assert!(index.rename(
        b"/.crosspoint/settings.json\0",
        b"/.crosspoint/moved.json\0"
    ));
    assert!(card::remove(c"/.crosspoint/state.json"));
    assert!(card::rmdir(c"/empty"));
    assert!(cache::remove_tree(c"/cache"));
    verifyFolders();
}
