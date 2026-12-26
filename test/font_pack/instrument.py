"""Expose private host observations in temporary copies. The product tree stays read only."""

import json
import os
import shutil
import subprocess

from corpus import FONTS, HERE, ROOT

RUST = ROOT / "rust"
FFI = RUST / "crates/xp-ffi/src"


def between(text, start, end):
    assert text.count(start) == 1, start
    a = text.index(start)
    return text[a:text.index(end, a)]


def sources(out):
    shutil.copy(FFI/"app/stable_owner.rs", out)
    shutil.copy(FFI/"placement.rs", out)
    shutil.copy(RUST/"crates/xp-core/src/font/stream.rs", out)
    status = (FFI / "app/status_glyphs.rs").read_text()
    (out / "status_glyphs.rs").write_text(status + """
impl Alphabet {
    pub fn owned_bytes(&self) -> usize { self.pixels.capacity() }
}
""")
    plan = (FFI/"ui_plan.rs").read_text()
    files = (FFI/"ui_plan/files.rs").read_text()
    assert files.count("impl Plan {") == 1
    (out/"ui_plan").mkdir(exist_ok=True)
    shutil.copy(FFI/"ui_plan/signature.rs", out/"ui_plan")
    (out/"ui_plan.rs").write_text(plan + "\nuse crate::{font_registry::Owner, font_runtime};\n"
                                  + files[files.index("impl Plan {"):] + (HERE/"files.rs").read_text())
    gray = (FFI/"page_render/gray.rs").read_text()
    # The packed mode has one allocation. Omit device rendering and band transfer.
    source = between(gray, "#[derive(Clone, Copy)]\n#[repr(C)]\nstruct Entry", "    #[inline(never)]")
    source += between(gray, "    unsafe fn bitmap(&self, id:", "    #[inline(never)]\n    #[optimize(speed)]\n    unsafe fn replay_packed")
    (out/"gray.rs").write_text(source + "}\n" + (HERE/"gray.rs").read_text())
    helpers = (RUST/"crates/xp-core/src/font/runtime/tests.rs").read_text().split("#[test]", 1)[0]
    (out/"cache.rs").write_text(helpers.replace("use crate::font::", "use xp_core::font::")
                                + (HERE/"cache.rs").read_text())
    for file in ("main.rs", "streams.rs"):
        shutil.copy(HERE/file, out)


def compile_host(out, workspace=RUST, alias=False):
    sources(out)
    env = dict(os.environ, RUSTC_BOOTSTRAP="1")
    env.setdefault("CARGO_BUILD_JOBS", "4")
    if alias:
        # A mutated rlib must never enter the normal host cache.
        env["CARGO_TARGET_DIR"] = str(out / "mutated-target")
        # Change only the cloned probe. The last pair has equal pixels and
        # geometry but must keep distinct addresses in retained storage.
        stream = out/"stream.rs"
        original = stream.read_text()
        assert original.count("return false;") == 1
        stream.write_text(original.replace("return false;", "return true;", 1))
        path = out/"main.rs"
        src = path.read_text()
        anchor = "let new_planes = BuiltinPlanes {"
        assert src.count(anchor) == 1
        path.write_text(src.replace(anchor, """
        let f = unsafe { Font::new(face) };
        let a = f.glyph_index(indices[indices.len()-1]).unwrap();
        let b = f.glyph_index(indices[indices.len()-2]).unwrap();
        offsets[a] = offsets[b];
        """ + anchor))
    cmd = ["cargo", "build", "--locked", "--lib", "-p", "xp-ui", "--features",
           "xp-core/chapter-test", "--message-format=json"]
    data = subprocess.check_output(cmd, cwd=workspace, env=env, text=True)
    args = ["rustc", "--edition=2021", "--test", "-Copt-level=1", "-Coverflow-checks=yes", "-Adead_code", "-Aunused_imports"]
    for line in data.splitlines():
        item = json.loads(line)
        if item["reason"] == "compiler-artifact" and item["target"]["name"] in ("xp_ui", "xp_core"):
            lib = next(p for p in item["filenames"] if p.endswith(".rlib"))
            args += ["--extern", item["target"]["name"] + "=" + lib, "-Ldependency=" + os.path.dirname(lib)]
    obj = out/"descriptors.o"
    subprocess.run([os.getenv("CXX", "c++"), "-std=c++20", "-I", out, "-I", FONTS,
                    "-c", HERE/"descriptors.cpp", "-o", obj], check=True)
    subprocess.run(args + ["-Clink-arg="+str(obj), out/"main.rs", "-o", out/"probe"],
                   check=True, cwd=workspace, env=env)
