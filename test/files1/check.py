"""Replay the J5A pointer permutation and trace both real Rust card pools."""
import hashlib
import itertools
from pathlib import Path
import random
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "test"))
from rust_host import cxx_command, rustc_cxx_link_args
import dispatch

SRC = ROOT / "rust/crates/xp-ffi/src"
FILES = SRC / "app/files"


def cases():
    # Both paths borrow terminated strings. Viewer supplies no directory rows.
    rng = random.Random(274)
    # Require a permutation change for equal numeric keys among both kinds.
    yield ["2.txt", "02/", "002.txt", "2/", "02.txt", "002/"] * 5
    yield []
    for n in (1, 2, 15, 16, 17, 31, 32, 65, 127, 512):
        yield ["A" + "0" * (i % 12) + "1.jpg" if i % 2 else "a1.JPG" for i in range(n)]
        yield [str(i) + ".png" for i in reversed(range(n))]
        yield [str(min(i, n - i)) + ".bmp" for i in range(n)]
    yield ["책" * 163 + f"{i}.txt" for i in range(34)]
    yield [f"{i:027}.txt" for i in range(33)]  # 32 x (31 bytes + NUL), then one
    # Two 480-byte records per chunk, leaving a 64-byte unused tail.
    for chunks in (16, 17, 32, 33, 125):
        yield [f"{i:0475}.txt" for i in reversed(range(2 * chunks))]
    for i in range(96):
        words = ["a1", "A01", "A1", "a001", "2", "10", "0", "000", "한글", "É", "é"]
        suffixes = [".JPG", ".jpeg", ".png"] if i % 2 else ["/", ".txt", ".epub", ".xtc"]
        yield [rng.choice(words) + rng.choice(suffixes) for _ in range(rng.randrange(17, 300))]
    for p in itertools.permutations(("a", "A", "02", "2", "0/")):
        yield list(p) * 5


def part(text, start, end):
    pos = text.index(start)
    return text[pos:text.index(end, pos)]


def native(work):
    # Files and Library now use the same native leaves.
    lc = (ROOT / "lib/LibraryIndex/LibraryCard.cpp").read_text()
    book = (ROOT / "src/util/BookPhysical.cpp").read_text()
    helpers = (ROOT / "lib/FsHelpers/FsHelpers.cpp").read_text()
    code = "namespace FsHelpers {\n" + part(helpers, "bool naturalLess(", "void sortFileList(")
    code += (HERE / "directory.inc").read_text() + "}\n"
    code += 'extern "C" {\n' + part(lc, "bool xp_card_open(", "bool xp_card_exists(")
    code += part(lc, "bool xp_card_exists(", "bool xp_card_rename(")
    code += part(lc, "uint8_t* xp_card_zeroed(", "void xp_card_error(")
    app = (ROOT / "src/activities/RustAppResources.cpp").read_text()
    code += part(app, "bool xp_book_show_hidden(", "const XpAppResources& rustAppResources(")
    code += part(book, "bool xp_book_less(", "bool xp_book_remove_dir(")
    code += "}\n"
    (work / "leaves.inc").write_text(code)
    subprocess.run([*cxx_command(), "-std=c++20", "-I", work, "-c", HERE / "trace.cpp",
                    "-o", work / "trace.o"], check=True)


def harness(work):
    # Trim only services beyond rmdir (UI, book/cache mutations) and use all
    # shipping storage code up to the listing predicate, plus Viewer's order.
    (work / "library").mkdir()
    # The old exhaustion transcript holds two entries from one parent.
    # Keep that private pool check here only. Shipping next lends just one.
    (work / "library/card.rs").write_text((SRC / "library/card.rs").read_text() + """
impl<'a> Handle<'a> {
    pub(crate) fn sibling(&mut self) -> Option<Handle<'a>> {
        self.reservation.pool.acquire(c"", Some(&self.file))
    }
}
""")
    shutil.copy(SRC / "library/next.rs", work / "library")
    builder = (SRC / "library/builder.rs").read_text()
    (work / "library/builder.rs").write_text(
        "use super::card; use core::sync::atomic::{AtomicBool, Ordering}; pub enum Stats {}\n"
        "mod log {pub fn error(s: &core::ffi::CStr) {println!(\"error {s:?}\");}}\n"
        + part(builder, "const DIRTY:", "#[cfg")
        + part(builder, "fn ext(name:", "fn hidden(")
        + part(builder, "pub(crate) fn supported", "struct Index")
        + part(builder, "static DIRTY_IN_MEMORY:", "fn clear_dirty("))
    scan_sources(work)
    probe = dispatch.methods(work, FILES.parent, (HERE / "probe.rs").read_text())
    probe += '\nunsafe extern "C" { safe fn scenario(i:i32); safe fn heapCases() -> u32; }\n'
    (work / "probe.rs").write_text(probe)
    obj = work / "trace.o"
    if sys.platform == "darwin":
        links = ["-C", f"link-arg={obj}", "-C", "link-arg=-lc++"]
    else:
        links = rustc_cxx_link_args(obj)
    subprocess.run(["rustc", "--edition=2021", work / "probe.rs", *links,
                    "-o", work / "probe"], cwd=ROOT / "rust", check=True)

    # Rewinding before the live entry drops must be a compile-time error.
    (work / "conflict.rs").write_text(probe + '''
fn conflict(pool: &library::card::FilesPool) {
    let mut dir = pool.open(c"/").unwrap();
    let child = dir.next().unwrap();
    dir.rewind();
    drop(child);
}
''')
    rejected = subprocess.run(["rustc", "--edition=2021", "--emit=metadata", work / "conflict.rs",
                               "-o", work / "conflict.rmeta"], cwd=ROOT / "rust",
                              capture_output=True, text=True)
    if not rejected.returncode or "error[E0499]" not in rejected.stderr or "dir.rewind()" not in rejected.stderr:
        raise AssertionError("parent could be reused before the child drops:\n" + rejected.stderr)


def scan_sources(work):
    out = work / "app/files"
    out.mkdir(parents=True)
    shutil.copy(SRC / "app/stable_owner.rs", out.parent)
    body = (FILES / "storage.rs").read_text()
    storage = "use super::allocate; use crate::app::stable_owner::StableOwner; use core::ffi::CStr;\n"
    (out / "storage").mkdir()
    # Record before the directory rule, which can skip the native comparator.
    order = (FILES / "storage/order.rs").read_text()
    rule = "match (a.to_bytes(), b.to_bytes())"
    assert order.count(rule) == 1
    (out / "storage/order.rs").write_text(order.replace(rule, "super::pair(a, b); " + rule))
    storage += part(body, "mod order;", "    fn exists(")
    storage += "    fn rmdir(&self, path: &CStr) -> bool;\n}\n"
    storage += part(body, "const CHUNK_BYTES:", "pub fn join(").replace(
        "home_books::book_kind(name).is_some() || image_path(name)", 'name.ends_with(b".txt")')
    storage += body[body.index("pub(in crate::app) fn ordered_names"):]
    storage += """
type Text = std::ffi::CString;
trait Borrow { fn card_name(&self) -> &CStr; }
impl Borrow for Text { fn card_name(&self) -> &CStr { self.as_c_str() } }
unsafe extern "C" { safe fn checkOrder(input:*const *const u8, actual:*const *const u8, n:usize); }
// Identify equal names by their original positions, never by their bytes.
thread_local! {
    static POSITIONS: std::cell::RefCell<std::collections::HashMap<*const u8, usize>> =
        Default::default();
}
fn begin(input: &[*const u8]) {
    if std::env::args().nth(1).as_deref() == Some("pairs") {
        eprintln!("sort {}", input.len());
        POSITIONS.replace(input.iter().copied().zip(0..).collect());
    }
}
fn pair(a: &CStr, b: &CStr) {
    POSITIONS.with_borrow(|ids| {
        if !ids.is_empty() {
            eprintln!("{} {}", ids[&a.as_ptr().cast()], ids[&b.as_ptr().cast()]);
        }
    });
}
pub fn check(card:&impl Storage, lines:&[Text]) {
    let input:Vec<_> = lines.iter().map(|s| s.as_ptr().cast()).collect();
    begin(&input);
    let order = ordered_names(card, lines).unwrap();
    let actual:Vec<_> = order.iter().map(|name| input[name.0]).collect();
    checkOrder(input.as_ptr(), actual.as_ptr(), actual.len());

    // Also exercise Files offsets, including the first and last name of
    // every occupied chunk. The slow walk is independent of the table.
    let mut chunks: Option<Box<Chunk>> = None;
    let mut tail = &mut chunks;
    let mut bytes = 0;
    let mut rows = Vec::new();
    for text in lines {
        let record = text.as_bytes_with_nul();
        if tail.as_ref().is_some_and(|c| c.used + record.len() > c.data.len()) {
            tail = &mut tail.as_mut().unwrap().next;
        }
        let chunk = tail.get_or_insert_with(|| {
            bytes += 1024;
            Box::new(Chunk { data: [0; 1024], used: 0, next: None })
        });
        rows.push(Name(bytes - 1024 + chunk.used));
        chunk.data[chunk.used..][..record.len()].copy_from_slice(record);
        chunk.used += record.len();
    }
    let head = chunks.as_deref();
    let table = ChunkIndex::new(head, bytes);
    let names = Names::Files(&table);
    let walk = |name: &Name| name.in_chain(head).unwrap();
    for (name, text) in rows.iter().zip(lines) {
        assert_eq!(walk(name), text.as_c_str());
        assert_eq!(names.get(*name), Some(walk(name)), "offset {}", name.0);
    }
    let input: Vec<_> = rows.iter().map(|n| walk(n).as_ptr().cast()).collect();
    begin(&input);
    order::sort(card, &names, &mut rows).unwrap();
    let actual: Vec<_> = rows.iter().map(|n| walk(n).as_ptr().cast()).collect();
    checkOrder(input.as_ptr(), actual.as_ptr(), actual.len());
}
"""
    (out / "storage.rs").write_text(storage)
    card = (FILES / "device/card.rs").read_text()
    code = "use super::storage::{self, File, Storage, Scratch};\nmod card {use super::*;\n"
    code += part(card, "pub(in crate::app) use crate::library::card::", "use xp_core::book::cache_key;")
    code += part(card, "impl File for Handle", "// Only the synchronous")
    code += part(card, "impl<'a> Storage", "    fn exists(")
    code += part(card, "    fn rmdir(", "    fn sleep_image_changed(")
    code += "}}\npub(in crate::app) use card::Card;"
    (out / "device.rs").write_text(code)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp)
        native(path)
        harness(path)
        contracts = subprocess.check_output([path / "probe", "contracts"])
        expected = (HERE / "contracts.txt").read_bytes()
        if contracts != expected:
            raise AssertionError("label or slot transcript changed:\n" + contracts.decode())
        exhaustion = subprocess.check_output([path / "probe", "exhaustion"])
        if exhaustion != (HERE / "exhaustion.txt").read_bytes():
            raise AssertionError("two-directory transcript changed:\n" + exhaustion.decode())
        inputs = list(cases())
        data = "".join(" ".join(s) + "\n" for s in inputs).encode()
        run = subprocess.run([path / "probe", "pairs"], input=data, capture_output=True, check=True)
        # Ordered (left, right) indices for Viewer then Files on each input at f36c87d45.
        digest = hashlib.sha256(run.stderr).hexdigest()
        if digest != "518488edbedd88004e945b28a20167da69bbb88d9e9b1d290c1f2947db54f366":
            raise AssertionError(f"comparison sequence changed: {digest}")
        trace = run.stdout
        expected = (HERE / "trace.txt").read_bytes()
        if trace != expected:
            raise AssertionError("card call order or result changed:\n" + trace.decode())
        for event, fault in ((b"drop -1\n", b""), (b"seek 4\n", b"seek 0\n"),
                             (b"close 1\n", b"close 1\nclose 1\n")):
            assert trace.replace(event, fault, 1) != expected
        print(len(inputs), "permutations including heap fallback and 8 paired card traces, labels and invalid-slot reuse")
