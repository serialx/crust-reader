"""Keep raw EPUB logging callbacks behind the compile-time level filter."""
from pathlib import Path
import sys

from idiom_ratchet import lex

ROOT = Path("rust/crates/xp-ffi/src")
# Same field name, different service ABI. Qualify both path and receiver
# so that a new EPUB call in one of these modules still fails.
OTHER_TABLES = {
    "settings/browser.rs": "IO",
    "settings/wifi.rs": "XP_WIFI_STORAGE",
    "app/epub/book_owner/source_cover.rs": "XP_SOURCE_COVER",
    "app/catalog/opds/native.rs": "XP_OPDS_BROWSER",
    "app/epub/test_support/resource_frame.rs": "self",
}


def violations(path, source):
    if "log" not in source:
        return
    tokens, lines, _ = lex(source)
    for i, token in enumerate(tokens):
        token = token.removeprefix("r#")
        if token not in ("log", "log_enabled") or i < 2 or tokens[i - 1] != ".":
            continue
        # A callback call needs parentheses. A method call or a borrowed
        # function pointer (e.g. the percent dialog) is not an invocation.
        end = i + 1
        while tokens[end:end + 1] == [")"]:
            end += 1
        if end == i + 1 or tokens[end:end + 1] != ["("]:
            continue
        receiver = tokens[i - 2]
        if path == "app/epub/logging.rs" and receiver == "self":
            continue
        if token == "log" and receiver == OTHER_TABLES.get(path):
            continue
        yield f"{path}:{lines[i]}: raw .{token} callback, use log_on or log_line"


def main():
    if not (ROOT / "app/epub/logging.rs").is_file():
        sys.exit("missing EPUB logging leaf, run at the repository root")
    errors = [error for path in sorted(ROOT.rglob("*.rs"))
              for error in violations(path.relative_to(ROOT).as_posix(), path.read_text())]
    if errors:
        sys.exit("\n".join(errors))
    print("EPUB logging callbacks confined to logging.rs")


if __name__ == "__main__":
    main()
