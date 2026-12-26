#!/usr/bin/env python3
"""Preview one Rust cleanup. Only --apply writes files. See docs/contributing/rust.md."""
import argparse
from collections import Counter, defaultdict
import difflib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

from idiom_ratchet import CLIPPY, children, clippy_counts, lex, modules, scan

CRATES = Path("rust/crates")
GUARD = re.compile(r"^#!\[(allow|deny|forbid)\(unsafe_code\)\]$")

# Exact reviewed declarations. No inference from argument types. In particular
# xp_rt_model_unlock requires ownership. esp_timer_get_time and xp_web_ticks
# require the system timer conversion callback to be initialized first.
SAFE = {
    "fn abort() -> !;": "C abort terminates the process without reading caller state.",
    "fn heap_caps_get_free_size(caps: u32) -> usize;": "The heap query sums free bytes for any capability mask.",
    "fn heap_caps_get_largest_free_block(caps: u32) -> usize;": "The heap query reports a size for any capability mask.",
    "fn xp_web_heap() -> i32;": "WebPhysical reads free heap without a web session.",
    "fn xp_web_api() -> i32;": "WebPhysical returns the constant plugin API version.",
    "fn xp_web_vectors() -> bool;": "WebPhysical returns a compile-time font flag.",
    "fn xp_web_usb_supported() -> bool;": "TransferRadio returns a compile-time USB capability.",
}


def guards(files):
    graph, unsafe, existing = {}, set(), {}
    for path, text in files.items():
        ts, _, pairs = lex(text)
        graph[path] = {child for child, _ in children(path, modules(ts, pairs), files)}
        if set(ts).intersection({"unsafe", "no_mangle", "export_name", "link_section", "global_asm"}):
            unsafe.add(path)
        # A module can document itself or set other lints before its guard.
        first = "#![forbid(unsafe_code)]\n"
        if text.startswith(first) and scan(text[len(first):])[0].get("forbid"):
            yield path, text[len(first):]
        if "forbid" in ts and scan(text)[0].get("forbid"):
            existing[path] = "forbid"
        elif match := GUARD.match(text.split("\n", 1)[0]):
            existing[path] = match[1]
    # Forbid propagates through the entire module tree and cannot be undone.
    mixed = unsafe.copy()
    while True:
        parents = {name for name, edges in graph.items() if edges & mixed}
        if parents <= mixed:
            break
        mixed.update(parents)
    deny = mixed - unsafe
    exceptions = {child for parent in deny for child in graph[parent] if child in unsafe}
    for path, text in files.items():
        if path in mixed and existing.get(path) == "forbid":
            raise ValueError(f"{path}: refusing to weaken forbid(unsafe_code)")
        if path in unsafe and path not in exceptions:
            continue
        level = "allow" if path in exceptions else "deny" if path in deny else "forbid"
        if existing.get(path) == level:
            continue
        if path in existing:
            text = text.split("\n", 1)[1]
        yield path, f"#![{level}(unsafe_code)]\n" + text


def declarations(text):
    """Change only ordinary one-line declarations in real C extern blocks."""
    ts, numbers, pairs = lex(text)
    lines = text.splitlines(keepends=True)
    for i, t in enumerate(ts):
        if t != "extern" or ts[i:i + 3] != ["extern", '"C"', "{"]:
            continue
        line = numbers[i] - 1
        for j in range(i + 3, pairs[i + 2]):
            if ts[j] != "fn" or ts[j + 1] not in SAFE_NAMES:
                continue
            index = numbers[j] - 1
            declaration = lines[index].strip().removeprefix("pub(crate) ")
            if declaration.startswith("safe fn "):
                continue
            if declaration not in SAFE or "link_name" in ts[i:j]:
                raise ValueError(f"unreviewed declaration at line {index + 1}: {declaration}")
            if lines[line].strip() == 'extern "C" {':
                lines[line] = lines[line].replace("extern", "unsafe extern")
            elif lines[line].strip() != 'unsafe extern "C" {':
                raise ValueError(f"check the extern block at line {line + 1}")
            indent = lines[index][:len(lines[index]) - len(lines[index].lstrip())]
            lines[index] = (f"{indent}// SAFETY: {SAFE[declaration]}\n" +
                            lines[index].replace("fn ", "safe fn ", 1))
    return "".join(lines)


SAFE_NAMES = {sig.split("(")[0].split()[1] for sig in SAFE}


def remove_wrappers(text):
    # Only a direct query or abort with literal arguments. A helper taking a
    # pointer, an arbitrary nested call or a dereference is never unwrapped.
    ts, numbers, pairs = lex(text)
    lines = text.splitlines(keepends=True)
    for i, token in enumerate(ts):
        if token != "unsafe" or ts[i + 1:i + 2] != ["{"]:
            continue
        end = pairs[i + 1]
        start_line, end_line = numbers[i] - 1, numbers[end] - 1
        body = ts[i + 2:end]
        if start_line == end_line:
            if body[:2] == ["crate", "::"]:
                body = body[2:]
            if not body or body[0] not in SAFE_NAMES or body[1:2] != ["("]:
                continue
            if any(not re.fullmatch(r"[0-9]+|MALLOC_CAP_\w+|[()|<]", t) for t in body[2:]):
                continue
            line = lines[start_line]
            if line.count("unsafe {") == 1:
                lines[start_line] = re.sub(r"unsafe \{ ([^{}]+) \}", r"\1", line)
        elif body == ["Blocks", "{", "internal", ":", "heap_caps_get_largest_free_block",
                      "(", "MALLOC_CAP_INTERNAL", ")", ",", "psram", ":",
                      "heap_caps_get_largest_free_block", "(", "MALLOC_CAP_SPIRAM", ")", ",", "}"]:
            if lines[start_line].strip() == "unsafe {" and lines[end_line].strip() == "}":
                lines[start_line] = lines[end_line] = ""
                for j in range(start_line + 1, end_line):
                    lines[j] = lines[j].removeprefix("    ")
    return "".join(lines)


# Use only atomic, machine-applicable suggestions. C3-specific casts and
# conversions can be necessary on the host. Control-flow changes need review.
MECHANICAL = {
    "clippy::derivable_impls", "clippy::manual_is_multiple_of", "clippy::manual_range_contains",
    "clippy::mem_replace_with_default", "clippy::needless_borrow",
    "clippy::new_without_default", "clippy::precedence", "clippy::unwrap_or_default",
}


def repairs(files, diagnostics):
    clippy_counts(diagnostics)  # refuse partial output
    edits = defaultdict(list)
    for line in diagnostics:
        event = json.loads(line)
        if event["reason"] != "compiler-message":
            continue
        message = event["message"]
        lint = (message["code"] or {}).get("code")
        if lint not in MECHANICAL and lint != "clippy::useless_conversion":
            continue
        for child in message["children"]:
            spans = child["spans"]
            if not spans or any(s["suggestion_applicability"] != "MachineApplicable" or
                                s["suggested_replacement"] is None for s in spans):
                continue
            paths = {(Path("rust") / s["file_name"]).as_posix() for s in spans}
            if len(paths) != 1 or not paths <= files.keys():
                continue
            path, = paths
            # GlyphTarget dimensions are i32 on every target. C long and
            # pointer-sized integer conversions elsewhere can vary on hosts.
            if lint == "clippy::useless_conversion" and not (
                    path == "rust/crates/xp-ffi/src/page_render/images/resident.rs"
                    and all(s["suggested_replacement"] in ("target.glyphs.width", "target.glyphs.height")
                            for s in spans)):
                continue
            group = [(s["byte_start"], s["byte_end"], s["suggested_replacement"]) for s in spans]
            if any(a <= d and c <= b for a, b, _ in group for c, d, _ in edits[path]):
                continue  # rerun Clippy to recompute nested suggestions
            edits[path].extend(group)
    for path, replacements in edits.items():
        data = files[path].encode()
        for start, end, text in sorted(replacements, reverse=True):
            data = data[:start] + text.encode() + data[end:]
        yield path, data.decode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sweep", choices=("forbid", "safe", "clippy"))
    parser.add_argument("--apply", action="store_true")
    args = parser.parse_args()
    if not CRATES.is_dir():
        parser.error("run at the repository root")
    files = {p.as_posix(): p.read_text(encoding="utf-8") for p in sorted(CRATES.rglob("*.rs"))
             if "target" not in p.parts and not p.is_symlink()}
    if args.sweep == "forbid":
        # An include! fragment cannot start with an inner attribute.
        fragments = {os.path.normpath(Path(path).parent / name) for path, text in files.items()
                     for name in re.findall(r'include!\(\s*"([^"]+\.rs)"', text)}
        changes = dict(guards({p: s for p, s in files.items() if p not in fragments}))
        print(dict(Counter(text.splitlines()[0] for text in changes.values())), file=sys.stderr)
    elif args.sweep == "safe":
        changes = {p: remove_wrappers(declarations(s)) for p, s in files.items()
                   if p.startswith("rust/crates/xp-ffi/src/") and any(name in s for name in SAFE_NAMES)}
    else:
        diagnostics = subprocess.check_output(CLIPPY, cwd="rust", env=dict(os.environ, RUSTC_BOOTSTRAP="1"))
        changes = dict(repairs(files, diagnostics.splitlines()))
    changed = 0
    for path, text in sorted(changes.items()):
        if files[path] == text:
            continue
        changed += 1
        sys.stdout.writelines(difflib.unified_diff(files[path].splitlines(True), text.splitlines(True),
                                                 "a/" + path, "b/" + path))
        if args.apply:
            Path(path).write_text(text, encoding="utf-8")
    print(f"{changed} files {'changed' if args.apply else 'would change'}", file=sys.stderr)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(f"idiom sweep: {error}")
