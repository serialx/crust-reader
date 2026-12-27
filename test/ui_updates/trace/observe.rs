// SAFETY(unsafe_code): The host observer borrows the six canvas labels and row banks
// only inside synchronous trace calls while the test driver holds the resource guard.
mod bank;
mod buffers;
mod catalogue;
mod content;
use catalogue::Catalogue;
use content::Content;
extern "C" {
    fn identity(data: *const u8) -> u32;
    fn puts(line: *const c_char) -> i32;
}
thread_local! {
 static SITE:Cell<(&'static CStr,bool)>=const{Cell::new((c"none",false))};
 static BANKS:Cell<(u32,u32)>=const{Cell::new((0,0))};
}
fn tag(name: &'static CStr, checked: bool) {
    SITE.set((name, checked))
}
unsafe fn request(n: usize) -> Raw {
    let (site, checked) = SITE.get();
    acquire(n, site.as_ptr(), checked)
}
#[no_mangle]
extern "C" fn label_bytes() -> usize {
    size_of::<buffers::Label>()
}
unsafe fn mapped(out: *mut *const c_char) {
    let a = std::slice::from_raw_parts_mut(out, 6);
    a[2..].rotate_right(1);
    for (i, p) in a.iter().enumerate() {
        borrowed(c"chrome".as_ptr(), i as u32, *p);
    }
}
mod theme_tokens {
    pub struct Tokens {
        pub gap: i16,
        pub inset: i16,
        pub padding: i16,
        pub radius: u8,
        pub selection: u8,
        pub bold: bool,
    }
    pub fn refresh(_: i16) -> Tokens {
        Tokens {
            gap: 2,
            inset: 3,
            padding: 8,
            radius: 4,
            selection: 0,
            bold: false,
        }
    }
}
unsafe fn ids(c: Raw) -> (u32, u32) {
    let v = &*c.cast::<Content>();
    (
        identity(v.catalogue.strings.as_ptr()),
        identity(v.view.rows.as_ptr().cast()),
    )
}
unsafe fn remember_rows(c: &Catalogue, v: &content::View) {
    BANKS.set((
        identity(c.strings.as_ptr()),
        identity(v.rows.as_ptr().cast()),
    ))
}
unsafe fn row_banks(c: Raw) {
    let (a, b) = ids(c);
    println!("banks {} {}", a, b)
}
#[no_mangle]
unsafe extern "C" fn check_rows(c: Raw) {
    let (a, b) = BANKS.get();
    assert_eq!(ids(c), (a, b));
    println!("row-banks {} {}", a, b)
}
#[no_mangle]
unsafe extern "C" fn observed_text(c: Raw, id: u32) -> *const c_char {
    (*c.cast::<Content>()).view.text(id)
}
unsafe fn buffers(c: Raw) {
    let v = &(*c.cast::<Content>()).view;
    for i in 0..45 {
        borrowed(c"label".as_ptr(), i, v.labels[i as usize]);
    }
    for i in 0..=32 {
        borrowed(c"buffer".as_ptr(), i, v.text(0x40000000 + i));
    }
    borrowed(c"unknown".as_ptr(), 0, v.text(u32::MAX));
    borrowed(c"zero".as_ptr(), 0, v.text(0));
}
unsafe fn snapshot(c: Raw) {
    let data = &*c.cast::<Content>();
    let v = &data.view;
    let p = &v.painting;
    let cat = &data.catalogue;
    buffers(c);
    println!("cached {} {} {}", v.phase, v.dirty as u8, v.rows.len());
    if p.kind != FONTS || !matches!(p.phase, 2 | 3) {
        return;
    }
    check_rows(c);
    let rows = cat.rows(p.phase);
    println!("counts {} {}", rows, cat.families.len());
    for i in 0..=cat.families.len() {
        println!("visible {} {}", i, cat.visible(i));
    }
    for i in -1..=rows {
        println!(
            "special {} {} {} {}",
            i,
            cat.index(i),
            cat.download_all(i) as u8,
            cat.update_all(i) as u8
        );
    }
    for i in 0..v.rows.len() {
        println!("row {} {}", i, i as i16);
        borrowed(c"storage".as_ptr(), i as u32, v.values[i].ptr());
        for j in 0..4 {
            let k = i as u32 * 4 + j;
            borrowed(c"cell".as_ptr(), k, v.text(1 + k));
        }
    }
}
unsafe fn catalogue(c: Raw) {
    let data = &(*c.cast::<Content>()).catalogue;
    println!("catalogue {} {}", data.families.len(), data.groups.len());
    let show = |name: &CStr, o| borrowed(name.as_ptr(), o, data.name(o).as_ptr());
    show(c"empty", 0);
    for &g in &data.groups {
        show(c"group", g);
    }
    for f in &data.families {
        println!(
            "family {} {} {} {} {} {} {} {}",
            f.name,
            f.description,
            f.start,
            f.count,
            f.total,
            f.mask,
            f.installed as u8,
            f.update as u8
        );
        show(c"name", f.name);
        show(c"description", f.description);
        for i in 0..f.count {
            let file = manifest::File::read(&data.files, f.start + i);
            println!("file {} {} {}", file.name, file.size, file.crc);
            show(c"filename", file.name);
        }
    }
}
