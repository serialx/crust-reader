"""Deliberately remove linked Settings section continuations from a qualified X3 audit."""

import argparse
import gc
from pathlib import Path
import re
from unittest.mock import patch

import screen_stack as stack
import settings_section as section

PREPARE = "<xp_ffi::app::settings::painted::Frame>::prepare"
ROUTES = {
    "settings-section/prepare", "settings-clock/prepare", "settings-section/rebuild-immediate",
    "settings-section/rebuild-popup",
} | {f"settings-{owner}/measure-sd-{end}" for owner in ("section", "clock") for end in ("open", "read", "error")}


def omissions(image):
    """One required call, callback or slot load for each step of the section paths."""
    build, clock = section.EDITOR + ">::build", section.CLOCK + ">::build"
    commit = image.one("<xp_ui::settings::section::Visit>::commit::")
    rebuild = image.one("<xp_ffi::app::settings::section::edits::Store as xp_ui::settings::section::Edits>::rebuild")
    reserve = image.one("<alloc::raw_vec::RawVecInner>::try_reserve_exact")
    rows = section.ROWS if section.ROWS in image.frame else PREPARE
    height = section.height_callback(image.blocks, rows)
    calls = [
        (section.EDITOR + ">::render_section", build, "section build"),
        (build, PREPARE, "section preparation"),
        (clock, PREPARE, "clock preparation"),
        (PREPARE, section.SHOW, "recorded list"),
        (rows, section.VIEW, "row layout"),
        (rows, height, "row height callback"),
        (section.EDITOR + ">::poll", section.EDITOR + ">::activate", "activation"),
        (section.EDITOR + ">::activate", section.EDITOR + ">::show::choose", "popup choice"),
        (section.EDITOR + ">::choose", commit, "popup commit"),
        (commit, rebuild, "dirty rebuild"),
        (rebuild, reserve, "row allocation"),
    ]
    return [(caller, "<" + re.escape(target) + ">$", name) for caller, target, name in calls]


def check(folder, tool_prefix):
    report = stack.read(folder / "simple-screen-stack.json")
    image = stack.Image(folder / "stack/candidate/default", tool_prefix)
    assert image.digest == report["elf"]
    missing = ROUTES - report["routes"].keys()
    assert not missing, ("missing Settings routes", sorted(missing))
    for caller, pattern, name in omissions(image):
        original = image.blocks[caller]
        image.blocks[caller] = "\n".join(l for l in original.splitlines() if not re.search(pattern, l)) + "\n"
        assert len(image.blocks[caller]) < len(original), (name, pattern)
        image.outgoing.cache_clear()
        try:
            with patch.object(stack, "Image", return_value=image):
                stack.audit(folder, None, report["mode"], gh_release=report.get("gh_release", False))
        except AssertionError as error:
            assert caller in str(error), (name, error)
        else:
            raise AssertionError(("accepted missing instruction", name, caller))
        finally:
            image.blocks[caller] = original
            image.outgoing.cache_clear()
            image.proof.clear()
            image.restored.clear()
            gc.collect()
        print("rejected missing", name, "in", caller)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--audit", required=True, type=Path)
    parser.add_argument("--tool-prefix", default="riscv32-esp-elf-")
    if not __debug__:
        parser.error("run with assertions enabled")
    options = parser.parse_args()
    check(options.audit, options.tool_prefix)
