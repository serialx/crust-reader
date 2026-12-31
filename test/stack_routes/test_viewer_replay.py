"""Guard the stored calls and the private source of the image viewer."""

from pathlib import Path
import tempfile
import unittest

from linked import ConfigError
import image_files
import popup_layer as popups
import replay_owners as owners
import viewer_replay as viewer


PNG = "<xp_ffi::png::Services as xp_core::png::Source>::"
SINK = "<xp_ffi::png::Services as xp_core::image::Sink>::"
BYTES = "<xp_ffi::png::Services as xp_core::image::cache::ByteSink>::"


def linked():
    """The smallest image that has every viewer leaf and stored call."""
    tables = viewer.LOADERS
    names = {n for caller, targets, _ in tables for n in (caller, *targets)} | {
        *viewer.STEPS, *viewer.SERVICES, *viewer.OBJECTS.values(), viewer.ROWS}
    pipeline = "<xp_core::image::Pipeline>::row::<xp_ffi::png::Services>"
    direct = {n: set() for n in names | {pipeline, viewer.LOAD}}
    direct[viewer.LOAD] = {caller for caller, _, _ in viewer.LOADERS} | {pipeline, *viewer.STEPS}
    traces = {caller: [("1", [caller], [source + "1"])] for caller, _, source in tables}
    for caller in viewer.STEPS:
        traces[caller] = [("2", [PNG + "read", caller], ["png.rs:27", "mod.rs:1"])]
    traces[pipeline] = [("2", [SINK + "target", pipeline], ["png.rs:73", "mod.rs:1"])]
    return direct, traces, pipeline


def edges(direct, traces):
    found = {}
    for _, caller, target, source in viewer.bindings(set(direct), traces):
        assert any(source in loc for _, _, locs in traces[caller] for loc in locs)
        found.setdefault(caller, set()).add(target)
    return found


class ViewerReplay(unittest.TestCase):
    def test_recorded_path_and_source_root_are_independent(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            relative = "crates/xp-core/src/image/mod.rs"
            original = root / "build/rust" / relative
            copy = root / "rust" / relative
            for path, method in ((original, "read"), (copy, "poll")):
                path.parent.mkdir(parents=True)
                path.write_text(f"self.input.{method}()")
            location = f"{original}:1 (discriminator 1)"
            self.assertEqual(viewer.step_targets(["decoder"], [location]), (viewer.READ,))
            for loc in (location, f"./{relative}:1"):
                self.assertEqual(viewer.step_targets(["decoder"], [loc], root), (viewer.OBJECTS["poll"],))

    def test_missing_source_never_falls_back_to_the_build_tree(self):
        with tempfile.TemporaryDirectory() as directory:
            original = viewer.RUST / "crates/xp-core/src/image/mod.rs"
            with self.assertRaisesRegex(ConfigError, "crates/xp-core/src/image/mod.rs"):
                viewer.source_line(f"{original}:1", Path(directory))


    def test_load_reaches_every_decoder(self):
        direct, traces, pipeline = linked()
        found = edges(direct, traces)
        viewer.check(direct, traces, found)
        self.assertEqual(found[pipeline], {viewer.DECODE + "target"})
        self.assertEqual(found[viewer.WRITE], {viewer.STREAM})
        # Painting is shared by three owners. Loading belongs to the popup base.
        groups = {caller: group for group, caller, _, _ in viewer.bindings(set(direct), traces)}
        self.assertNotIn("xp_viewer_hint_next", groups)
        self.assertEqual(groups[viewer.WRITE], viewer.UNDERLAY)

    def test_inlined_pipeline_is_bound(self):
        direct, traces, pipeline = linked()
        closure = "xp_ffi::png::render::<xp_ffi::png::Services>::{closure#0}"
        # A thunk makes no stored call and gets no binding.
        self.assertNotIn(closure, edges(direct, traces))
        del direct[pipeline], traces[pipeline]
        direct[viewer.LOAD].discard(pipeline)
        traces[closure] = [("2", [SINK + "target", closure], ["png.rs:73", "mod.rs:1"])]
        rows = "<&mut dyn for<'a> core::ops::function::FnMut<(xp_core::image::Row<'a>, usize)> as added>::call_mut"
        traces["xp_ffi::png::decode_rows"].append(("4", [rows], ["function.rs:1"]))
        found = edges(direct, traces)
        self.assertEqual(found[closure], {viewer.DECODE + "target"})
        viewer.check(direct, traces, found)
        del found[closure]
        with self.assertRaisesRegex(ConfigError, "Unbound viewer call in xp_ffi::png::render"):
            viewer.check(direct, traces, found)

    def test_missing_or_new_call_stops_the_audit(self):
        direct, traces, pipeline = linked()
        found = edges(direct, traces)
        with self.assertRaisesRegex(ConfigError, "Unbound viewer call in xp_gif::decode"):
            viewer.check(direct, traces, {k: v for k, v in found.items() if k != "xp_gif::decode"})
        with self.assertRaisesRegex(ConfigError, "does not reach its decoder"):
            viewer.check({viewer.LOAD: set()}, traces, found)
        added = "xp_gif::added"
        direct[pipeline] = {added}
        traces[added] = [("3", [added], ["lib.rs:1"])]
        with self.assertRaisesRegex(ConfigError, "Unbound viewer call in xp_gif::added"):
            viewer.check(direct, traces, found)
        with self.assertRaisesRegex(ConfigError, "Expected one viewer leaf"):
            list(viewer.bindings(set(direct) - {viewer.STREAM}, traces))

    def test_step_gets_only_the_callback_of_its_call(self):
        self.assertEqual(viewer.step_targets([PNG + "read"], ["png.rs:27"]), (viewer.READ,))
        self.assertEqual(viewer.step_targets([BYTES + "image_diagnostic"], ["png.rs:39"]), (viewer.LOG,))
        for name in ("open", "write", "close", "abort"):
            self.assertEqual(viewer.step_targets([BYTES + name], ["png.rs:46"]), (viewer.WRITE,))
        # A merged call keeps no line. It stays charged with the whole record.
        self.assertEqual(viewer.step_targets(["xp_png_render"], ["png.rs:?"]), viewer.SERVICES)
        root = viewer.RUST / "crates/xp-core/src"
        lines = (root / "gif/decoder/lib.rs").read_text().splitlines()
        for text, target in ((".input.read(", "read"), (".input.diagnostic(", "diagnostic"),
                             (".input.poll(", "poll"), ("sink.row(", "row")):
            line = next(i for i, l in enumerate(lines, 1) if text in l)
            self.assertEqual(viewer.step_targets(["xp_gif::decode"], [f"./crates/xp-core/src/gif/decoder/lib.rs:{line}"]),
                             (viewer.OBJECTS[target],))
        lines = (root / "image/mod.rs").read_text().splitlines()
        line = next(i for i, l in enumerate(lines, 1) if "= match row.pixel_type {" in l)
        self.assertEqual(viewer.step_targets(["png"], [f"./crates/xp-core/src/image/mod.rs:{line}"]), ())

    def test_new_callback_stops_the_audit(self):
        direct, traces, pipeline = linked()
        for functions, location in ((PNG + "seek", "png.rs:27"),
                                    ("<xp_ffi::png::Services as xp_core::added::Trait>::read",
                                     "./crates/xp-ffi/src/png.rs:21"),
                                    ("xp_gif::decode", "./crates/xp-core/src/gif/decoder/lib.rs:1")):
            with self.subTest(functions=functions):
                changed = {**traces, pipeline: [*traces[pipeline], ("9", [functions, pipeline], [location, "mod.rs:1"])]}
                with self.assertRaisesRegex(ConfigError, "Unknown decoder callback"):
                    list(viewer.bindings(set(direct), changed))
        with self.assertRaisesRegex(ConfigError, "Missing decoder calls in xp_gif::decode"):
            list(viewer.bindings(set(direct), {k: v for k, v in traces.items() if k != "xp_gif::decode"}))

    def test_packed_output_never_opens_the_cache(self):
        direct, traces, _ = linked()
        found = edges(direct, traces)
        probe = viewer.DEVICE + "probe"
        direct[viewer.LOAD] |= {viewer.VIEWER, probe}
        direct[probe] = {viewer.VIEWER}
        direct[viewer.VIEWER] = {"xp_png_render"}
        traces["xp_png_render"].append(("3", [BYTES + "write"], ["png.rs:46"]))
        found = edges(direct, traces)
        direct[viewer.WRITE] = set(viewer.UNUSED[viewer.WRITE]) | {"kept"}
        unused = viewer.packed(direct, found)
        self.assertEqual(direct[viewer.WRITE] - unused[viewer.WRITE], {"kept"})
        # The cover conversion writes a file. It must not join the load.
        with self.assertRaisesRegex(ConfigError, "Review viewer outputs"):
            viewer.packed({**direct, viewer.LOAD: direct[viewer.LOAD] | {"convert"}, "convert": {viewer.VIEWER}}, found)
        with self.assertRaisesRegex(ConfigError, "Review the unused calls"):
            viewer.packed({**direct, viewer.WRITE: {"kept"}}, found)
        text = {}
        for path, part in viewer.OUTPUTS:
            text[path] = text.get(path, "") + part
        viewer.packed(direct, found, text)
        for path, part in viewer.OUTPUTS:
            with self.assertRaisesRegex(ConfigError, "Review the viewer output"):
                viewer.packed(direct, found, {**text, path: text[path].replace(part, "")})

    def test_only_the_popup_lends_its_base(self):
        body = f"auipc a0 # 42 <{viewer.REPLAY}>"
        blocks = {viewer.POPUP: body, viewer.REPLAY: f"42 <{viewer.REPLAY}>:", "other": ""}
        viewer.private(blocks)
        with self.assertRaisesRegex(ConfigError, "Review users"):
            viewer.private({**blocks, "other": body})
        with self.assertRaisesRegex(ConfigError, "Review users"):
            viewer.private({viewer.REPLAY: ""})
        capture = popups.CAPTURE
        self.assertIsNone(owners.exclusion((viewer.POPUP, capture), "capture", viewer.REPLAY))
        self.assertEqual(owners.exclusion(("home", capture), "capture", viewer.REPLAY), "viewer-local-source")
        # The blank page stays published after the viewer. It has no exclusion.
        for chain in (("home", capture), (viewer.POPUP, capture)):
            self.assertIsNone(owners.exclusion(chain, "capture", "xp_viewer_white_replay"))


class ImageFiles(unittest.TestCase):
    """Physical::scalar has no path, so its edge has no file open."""

    def setUp(self):
        self.rust = {"images.rs": image_files.IMAGES.read_text()}
        self.native = image_files.NATIVE_SOURCE.read_text()

    def test_sources(self):
        used = image_files.check_sources()
        self.assertTrue({"Now", "Seek", "Close"} <= used)
        self.assertFalse(used & image_files.PATHS.keys())

    def test_scalar_open_or_changed_switch_stops_the_audit(self):
        def fails(text, rust=None, native=None):
            with self.assertRaisesRegex(ConfigError, text):
                image_files.check_sources(rust or self.rust, native or self.native)

        for name in image_files.PATHS:
            fails("path operation", dict(self.rust, more=f"fn x() {{ io.scalar(FileOp::{name}, 0); }}"))
        fails("Review a scalar call", dict(self.rust, more="fn x() { io.scalar(op, 0); }"))
        fails("Review a scalar call", dict(self.rust, more="fn x() { let f = Physical::scalar; }"))
        fails("Review Physical::scalar", {"images.rs": self.rust["images.rs"].replace("ptr::null(),", "path,")})
        fails("Review path operations|Review the native", native=self.native.replace(
            "return file->position();", "return Storage.exists(nullptr);"))
        fails("Review path operations", native=self.native.replace(
            "case XP_IMAGE_FILE_EXISTS:", "case XP_IMAGE_FILE_FOUND:"))
        fails("Review fall-through", native=self.native.replace("return file->position();", "file->position();"))

    def test_only_storage_calls_leave_the_edge(self):
        storage = {f"HalStorage::{n}(char const*)" for n in ("openPagePicture", "openFileForRead", "openFileForWrite", "exists", "remove")}
        direct = {image_files.SCALAR: {image_files.SWITCH}, image_files.SWITCH: storage | {"HalFile::seek(unsigned int)"}}
        self.assertEqual(image_files.children(direct), {"HalFile::seek(unsigned int)"})
        with self.assertRaisesRegex(ConfigError, "Review storage calls"):
            image_files.children({**direct, image_files.SWITCH: {"HalFile::seek(unsigned int)"}})
        with self.assertRaisesRegex(ConfigError, "Review the calls"):
            image_files.children({**direct, image_files.SCALAR: {image_files.SWITCH, "other"}})


if __name__ == "__main__":
    unittest.main()
