"""Exercise the firmware's repaint adapter with the real navigation and sync policies."""
import json
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
RUST = HERE.parents[1] / "rust"
out = Path(sys.argv[1]).resolve() / "choice"
out.mkdir(parents=True, exist_ok=True)

# The firmware owner also binds the radio and file system. Bring just its
# notification decision into the host harness, like candidate_effects.py.
owner = (RUST / "crates/xp-ffi/src/app/epub/manual_sync.rs").read_text()
start = owner.index("        Repaint => {")
arm = owner[start:owner.index("        MarkReturn =>", start)]
arm = arm.replace("(app.epub.child_selection_physical.wait_paint)()", "app.paint()")
(out / "main.rs").write_text((HERE / "choice_refresh.rs").read_text().replace("// REPAINT", arm))
(out / "Cargo.toml").write_text(f"""
[workspace]
[package]
name = "choice-refresh"
version = "0.0.0"
edition = "2021"
[[bin]]
name = "choice-refresh"
path = "main.rs"
[dependencies]
xp-ui = {{ path = {json.dumps(str(RUST / 'crates/xp-ui'))} }}
""")
subprocess.run(["cargo", "run", "--quiet", "--offline", "--manifest-path", out / "Cargo.toml"],
               cwd=RUST, check=True)
