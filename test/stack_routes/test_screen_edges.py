"""Drop one edge from real diagnostic disassembly and require qualification to fail."""

import argparse
import gc
from pathlib import Path
import re
from unittest.mock import patch

import screen_stack as stack


def check(audit, base, tool_prefix):
    image = stack.Image(audit / "stack/candidate/default", tool_prefix)
    chrome = image.one(stack.P + "paintChrome(")
    fallback = "<" + re.escape(stack.SCENE_PAINT) + ">$"
    def closure(name):
        return name.startswith("<xp_ffi::textm::native_draw<true, ") and " as core::ops::function::FnOnce<" in name
    # The compiler keeps with_shaping, its FnOnce body or both, as in screen_stack.py.
    shaping, = [n for n in image.outgoing("xp_ffi::textm::draw_pixels") if "::with_shaping::" in n or closure(n)]
    body = next((n for n in image.outgoing(shaping) if closure(n)), shaping)
    startup, koreader = "xp_ffi::app::startup::present", stack.KO_PRESENT
    cases = [
        (stack.RESOURCE, r"\sjr\s+a5$", "forward source"),
        (stack.RESOURCE, r"<xp_native_simple_chrome>$", "chrome"),
        (stack.VALID, r"\sjr\s+a5$", "forward validation"),
        (chrome, r"lw\s+a6,16\(a5\)", "theme footer slot"),
        (chrome, r"<PreparedHeader::paint\(.+>$", "prepared header"),
        (stack.SIMPLE, r"<xp_native_simple_screen>$", "admission"),
        (stack.SIMPLE, r"<xp_native_simple_next_band>$", "next band"),
        (stack.SIMPLE, r"<xp_native_simple_release>$", "release"),
        (stack.P + "prepareBands()", r"<xp_font_screen_seal>$", "font seal"),
        (startup, fallback, "startup fallback"),
        (startup, r"<xp_ffi::app::startup::resource>$", "startup callback"),
        (koreader, fallback, "KOReader fallback"),
        ("<" + stack.START + "enter", "<" + startup + ">$", "splash"),
        (body, r"\s(?:jalr|jr)\s+a3$", "SD prewarm"),
    ]
    for caller, pattern, description in cases:
        original = image.blocks[caller]
        modified = "\n".join(line for line in original.splitlines() if not re.search(pattern, line)) + "\n"
        assert len(modified.splitlines()) < len(original.splitlines()), (description, pattern)
        image.blocks[caller] = modified
        image.outgoing.cache_clear()
        try:
            with patch.object(stack, "Image", return_value=image):
                stack.audit(audit, base, "compare")
        except AssertionError as error:
            assert caller in str(error), (description, error)
            print(f"rejected missing {description} edge in {caller}")
        else:
            raise AssertionError(f"accepted missing {description} edge in {caller}")
        finally:
            image.blocks[caller] = original
            image.proof.clear()
            image.restored.clear()
            gc.collect()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--audit", required=True, type=Path)
    parser.add_argument("--tool-prefix", default="riscv32-esp-elf-")
    parser.add_argument("--base-audit", type=Path, help="regenerate the pinned comparison totals")
    options = parser.parse_args()
    check(options.audit, options.base_audit, options.tool_prefix)
