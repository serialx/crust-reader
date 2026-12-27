"""Source-only controls. No Rust fixture is compiled or executed."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check  # noqa: E402


def transcript(files):
    return [(s.key, s.line) for s in check.collect(files)]


class Census(unittest.TestCase):
    def test_local_string_cannot_be_a_permanent_lender(self):
        files = {"sample": """
            fn permanent() -> &'static str {
                let title = String::from("temporary");
                unsafe { std::str::from_utf8_unchecked(
                    std::slice::from_raw_parts(title.as_ptr(), title.len())) }
            }
        """}
        sites, errors = check.compare(files, {}, {})
        self.assertEqual([check.classify(s, {}) for s in sites], ["shorter-lived"])
        self.assertEqual(errors, ["sample loan permanent:2 new or changed (shorter-lived)"])

    def test_widened_input_and_raw_static_initializer(self):
        files = {"sample": """
            fn widen<'a>(text: &'a str) -> &'static str {
                unsafe { core::mem::transmute(text) }
            }
            static DATA: &'static [u8] = unsafe { from_raw_parts(p, 1) };
        """}
        sites, errors = check.compare(files, {}, {})
        self.assertEqual([s.name for s in sites], ["DATA", "widen"])
        self.assertEqual(check.classify(sites[1], {}), "shorter-lived")
        self.assertEqual(len(errors), 2)

    def test_equal_bodies_are_suspect_before_link(self):
        files = {"sample": """
            fn a() { return; }
            fn b() { /* formatting is immaterial */ return; }
            fn same() -> bool {
                core::ptr::fn_addr_eq(a as fn(), b as fn())
            }
        """}
        _, errors = check.compare(files, {}, {})
        self.assertIn("sample: identical identity bodies: a, b", errors)
        files["sample"] = files["sample"].replace("fn b() {", "fn b() { work();")
        self.assertFalse(check.identical_tags(files["sample"]))

    def test_caller_change_alone_invalidates_the_lender(self):
        path = "app/files/device/paint"
        original = """fn bytes(p: *const i8) -> &'static [u8] {
            unsafe { CStr::from_ptr(p).to_bytes() }
        }
        fn footer() {
            let labels = [c"safe".as_ptr()];
            labels.map(bytes);
        }"""
        files = {path: original}
        site, = check.collect(files)
        reviewed = {(site.key, check.digest(site.evidence)): "table"}
        proof = {"translation": check.digest(check.evidence(files, check.PROOFS["translation"]))}
        self.assertEqual(check.compare(files, reviewed, proof)[1], [])
        files[path] = original.replace('c"safe"', 'CString::new("tmp").unwrap()')
        self.assertEqual(check.compare(files, reviewed, proof)[1], [
            "translation: lender or use changed, review the classification"
        ])

    def test_order_and_duplicates(self):
        path = "app/catalog/opds"
        lines = ["self.client = None;", "self.headers = headers;"]
        files = {path: "\n".join(lines)}
        proof = {"opds": check.digest(check.evidence(files, check.PROOFS["opds"]))}
        files[path] = "\n".join(reversed(lines))
        self.assertEqual(check.compare(files, {}, proof)[1], [
            "opds: lender or use changed, review the classification"
        ])
        files = {"one": "unsafe impl Sync for Device {}"}
        site, = check.collect(files)
        reviewed = {(site.key, check.digest(site.evidence)): "lock"}
        files["one"] *= 2
        self.assertEqual(check.compare(files, reviewed, {})[1], [
            "one Sync Device:1 new or changed (unreviewed)"
        ])

    def test_new_claims_and_address_tags(self):
        files = {"sample": """// unsafe impl Sync for Ignored {}
            unsafe impl<T: Send> core::marker::Send for Buffer<T> {}
            unsafe impl Sync for Gate {}
            static TOKEN: u8 = 0;
            fn key() -> usize { &TOKEN as *const u8 as usize }
            fn mark() {}
            fn marker() -> usize { mark as usize }
            fn view() { let v: &'static [u8] = unsafe { from_raw_parts(p, n) }; }
            fn raw<'a>(p: *const u8) -> &'a [u8] { unsafe { from_raw_parts(p, 2) } }
        """, "src/marker.cpp": "return source->replay == visit;"}
        self.assertEqual(transcript(files), [
            ("sample Send Buffer", 2), ("sample Sync Gate", 3),
            ("sample tag key", 5), ("sample tag marker", 7),
            ("sample cast view", 8), ("sample adapter raw", 9),
            ("src/marker.cpp tag replay", 1),
        ])
        self.assertEqual(len(check.compare(files, {}, {})[1]), 7)

    def test_review_does_not_follow_a_changed_type(self):
        files = {"sample": "struct S(u32); unsafe impl Sync for S {}"}
        site, = check.collect(files)
        review = {(site.key, check.digest(site.evidence)): "owned"}
        files["sample"] = files["sample"].replace("u32", "UnsafeCell<u32>")
        self.assertEqual(check.compare(files, review, {})[1], [
            "sample Sync S:1 new or changed (unreviewed)", "sample Sync S missing or changed"
        ])

    def test_linked_marker_collision_and_absence(self):
        aliases = [(1, "alias_a"), (1, "alias_b"), (2, "xp_ffi[abcd]::mark")]
        target = ("xp_ffi::mark",)
        _, groups, errors = check.inspect_symbols(aliases, target)
        self.assertEqual(groups, {1: ["alias_a", "alias_b"]})
        self.assertFalse(errors)
        self.assertEqual(check.inspect_symbols(aliases + [(2, "other")], target)[2], [
            "0x2: shared identity: other, xp_ffi[abcd]::mark"
        ])
        self.assertEqual(check.inspect_symbols(aliases[:-1], target)[2], [
            "xp_ffi::mark: expected one address, got 0"
        ])


if __name__ == "__main__":
    unittest.main()
