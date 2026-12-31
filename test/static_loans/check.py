"""Review fence for permanent byte loans, thread claims and address tags.

Run from any directory with Python 3.11+. Optional --elf checks linked tags
(requires pyelftools and the matching GNU c++filt). This is a source census,
not a borrow checker. A fingerprint change means to read the lender again.
"""
import argparse
import hashlib
import re
import subprocess
import sys
from collections import defaultdict
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from idiom_ratchet import lex  # noqa: E402


@dataclass(frozen=True)
class Site:
    path: str
    line: int
    kind: str
    name: str
    evidence: str

    @property
    def key(self):
        return f"{self.path} {self.kind} {self.name}"


def functions(tokens, pairs):
    for i, word in enumerate(tokens[:-1]):
        if word != "fn" or not tokens[i + 1].isidentifier():
            continue
        j = i + 2
        while j < len(tokens) and tokens[j] not in ("{", ";", "}"):
            j = pairs.get(j, j) + 1
        if j in pairs and tokens[j] == "{":
            yield i, j, pairs[j]


BYTE = re.compile(r"& 'static (?:str\b|\[ u8 \]|(?:\w+ :: )*CStr\b|\[ \()")
RAW = re.compile(r"\b(?:from_raw_parts|from_ptr|from_ref|transmute\w*|as_ref)\b|& \*")
ADDRESS = re.compile(
    r"\b(?:fn_addr_eq|addr_eq)\b|as \* const \( \)"
    r"|(?:replay|release|callback|handler|mark)\b (?:as \w+ )?[!=] = (?!0\b)"
    r"|\bresource [!=]? ?= \w+ as usize"
)
# FaceTables goes through an inferred Option and Self::new, not a signature.
EXTRA = {("xp-shape/shared", "from_layout_font")}


def short_source(text):
    """Conservative triage for a new site, never grounds for approval."""
    return bool(
        re.search(
            r"\b(?:String|CString|Vec|Box) :: (?:new|from|with_capacity)\b"
            r"|\b(?:to_string|to_owned|to_vec|format|vec)\b"
            r"|: & (?!'static )(?:'\w+ )?(?:str|\[ u8 \])",
            text,
        )
    )


def declaration(tokens, pairs, name):
    for i, word in enumerate(tokens[:-1]):
        if word in ("struct", "enum", "union") and tokens[i + 1] == name:
            start = i + 2
            while tokens[start] not in (";", "{", "("):
                start += 1
            return " ".join(tokens[i:pairs.get(start, start) + 1])
    return ""


def rust_sites(path, source):
    tokens, lines, pairs = lex(source)
    statics = set()
    for i, t in enumerate(tokens[:-1]):
        if t == "static" and i + 2 < len(tokens):
            statics.add(tokens[i + 1 + (tokens[i + 1] == "mut")])
        if t == "unsafe" and tokens[i + 1] == "impl":
            j = tokens.index("{", i)
            head = " ".join(tokens[i:j])
            m = re.search(r"\b(Send|Sync) for (?:\w+ :: )*(\w+|\S)", head)
            if m:
                fields = declaration(tokens, pairs, m[2])
                yield Site(path, lines[i], *m.groups(), head + " " + fields)

    funcs = list(functions(tokens, pairs))
    aliases = set(re.findall(r"\btype (\w+) = & 'static (?:str|\[ u8 \])", " ".join(tokens)))
    names = {tokens[i + 1] for i, j, _ in funcs if "self" not in tokens[i:j]}
    for k, token in enumerate(tokens[:-1]):
        if token == "addr_of" and tokens[k + 1:k + 3] == ["!", "("] and tokens[k + 3] in statics:
            yield Site(path, lines[k], "tag", tokens[k + 3], " ".join(tokens[k:k + 5]))
        if token in ("const", "static") and tokens[k + 1].isidentifier():
            # An explicitly typed item initializer can bypass a return type.
            if tokens[k + 2:k + 3] != [":"]:
                continue
            j = k + 3
            while j < len(tokens) and tokens[j] not in (";", "}"):
                j = pairs.get(j, j) + 1
            item = " ".join(tokens[k:j])
            if BYTE.search(item) and RAW.search(item):
                yield Site(path, lines[k], "cast", tokens[k + 1], item)
            if re.search(r"as \* const \( \)|\b(?:tag|owner|identity) : &", item):
                yield Site(path, lines[k], "tag", tokens[k + 1], item)
    for i, j, end in funcs:
        name = tokens[i + 1]
        signature = " ".join(tokens[i:j])
        opening = tokens.index("(", i, j)
        close = pairs[opening]
        result = " ".join(tokens[close + 1:j])
        lifetime = re.search(r"& ('\w+) (?:str\b|\[ u8 \])", result)
        body = " ".join(tokens[j + 1:end])
        # Include direct literal returns as controls. A safe function may hide
        # an unbounded lifetime in a callee. Also check explicit local casts.
        if (
            BYTE.search(result)
            or "< 'static" in result and RAW.search(body)
            or aliases.intersection(result.split()) and RAW.search(body)
            or (path, name) in EXTRA
        ):
            yield Site(path, lines[i], "loan", name, signature + " " + body)
        elif lifetime and lifetime[1] not in tokens[opening:close] and RAW.search(body):
            yield Site(path, lines[i], "adapter", name, signature + " " + body)
        for k in range(j + 1, end):
            if tokens[k] == "'static" and tokens[k - 1] in ("&", "<"):
                window = " ".join(tokens[max(j, k - 8):min(end, k + 28)])
                if RAW.search(window) or tokens[k + 1] in ("[", "str"):
                    parameter = tokens[k - 4] in ("|", ",") and tokens[k - 2] == ":"
                    if parameter and not RAW.search(window):
                        continue
                    yield Site(path, lines[k], "cast", name, window)

        # Cover casts to untyped pointers or integers as well as direct
        # comparisons. Keep separate records for multiple tests in one body.
        for k in range(j + 1, end):
            word = tokens[k]
            if word not in ("fn_addr_eq", "addr_eq", "as", "resource", "replay",
                            "release", "callback", "handler", "mark", "&", "addr_of"):
                continue
            right = " ".join(tokens[k:min(end, k + 12)])
            left = " ".join(tokens[max(j, k - 6):k])
            cast = (word == "as" and tokens[k + 1] in ("usize", "u32", "u64", "*")
                    and tokens[k - 1] in names and tokens[k - 2] not in (".", "mut", "&")
                    and not right.startswith("as * const ( )")
                    and tokens[k - 1] not in tokens[i:j]
                    and not re.search(rf"\b{tokens[k - 1]} :", body)
                    and not re.search(rf"\b(?:let|let mut|Ok \() {tokens[k - 1]}\b", body))
            static = (
                word == "&" and tokens[k + 1] in statics and (
                    re.search(r"(eq|from_ref|owner :|tag :|identity :|[!=] =) (\( )?$", left + " ")
                    or "eq (" in left
                    or re.search(r"\b(?:tag|identity|marker|owner) =$", left)
                    or re.match(r"& \w+ (?:as |[!=] =)", right)
                )
            )
            if word == "as" and right.startswith("as * const ( )") and "replay as usize" in left:
                continue  # One comparison with two casts.
            chain = word == "as" and re.match(r"as fn \( \) as (usize|u32|u64)", right)
            if ADDRESS.match(right) or cast or static or chain:
                yield Site(path, lines[k], "tag", name, left + " " + right)


def native_sites(path, source):
    # Native presentation markers and static storage used as discriminants.
    text = re.sub(r"//[^\n]*|/\*.*?\*/", lambda m: "\n" * m[0].count("\n"), source, flags=re.S)
    pattern = re.compile(
        r"\b(replay|release|callback|handler|mark)\s*[!=]=\s*(?!nullptr\b)(\w+)"
        r"|[!=]=\s*&(\w+)\s*\[|[!=]=\s*&(\w+::\w+)"
    )
    # A native comparison may use an arbitrary field name. Catch a named
    # function or static declared in this file on either side as well.
    declared = set(re.findall(r"\bstatic\s+[\w:*<> ]+?\s+(\w+)\s*[=(;{]", text))
    functions = set(re.findall(r"\bstatic\s+[\w:*<> ]+?\s+(\w+)\s*\(", text))
    for match in re.finditer(r"(\w+)\s*[!=]=\s*&?(\w+)", text):
        if pattern.match(text, match.start()):
            continue
        for symbol in sorted(set(match.groups()) & (declared if "&" in match[0] else functions)):
            yield Site(path, text.count("\n", 0, match.start()) + 1, "tag", symbol, match[0])
    for m in pattern.finditer(text):
        yield Site(path, text.count("\n", 0, m.start()) + 1, "tag",
                   next(g for g in m.groups() if g), " ".join(m[0].split()))


def identical_tags(source):
    """Source warning, independent of whether an ELF retains two names."""
    tokens, _, pairs = lex(source)
    bodies = defaultdict(set)
    used = set()
    for k, token in enumerate(tokens):
        if token == "fn_addr_eq" and k + 1 in pairs:
            used.update(tokens[k + 2:pairs[k + 1]])
        elif tokens[k + 1:k + 2] == ["as"]:
            used.add(token)
    for i, j, end in functions(tokens, pairs):
        name = tokens[i + 1]
        if name in used:
            bodies[tuple(tokens[j + 1:end])].add(name)
    return [sorted(group) for group in bodies.values() if len(group) > 1]


def sources(root):
    generator = root / "scripts/gen_i18n.py"
    if generator.exists():
        yield "scripts/gen_i18n.py", generator.read_text()
    crates = root / "rust/crates"
    for p in sorted(crates.glob("*/src/**/*.rs")):
        crate, _, *rest = p.relative_to(crates).with_suffix("").parts
        key = "/".join(rest)
        yield key if crate == "xp-ffi" else f"{crate}/{key}", p.read_text()
    for directory in ("src", "lib"):
        for p in sorted((root / directory).rglob("*")):
            if p.suffix in (".h", ".hpp", ".cpp", ".cc", ".c"):
                yield str(p.relative_to(root)), p.read_text()


def collect(files):
    for path, text in files.items():
        if path.endswith(".py"):
            continue
        if path.startswith(("lib/", "src/")):
            yield from native_sites(path, text)
        else:
            yield from rust_sites(path, text)


# Ordered caller/lender evidence beyond the constructor itself. Keep these
# selections narrow so an unrelated edit does not invalidate the review.
# Tuples select complete Rust functions, including multiline producers.
# Patterns select ordered lines across callers or native initializers.
# Keys use xp-ffi/src-relative Rust module paths without the .rs extension.
PROOFS = {
    "translation": {
        "xp-ui/network/wifi_owner/view": ("tr",),
        "scripts/gen_i18n.py": r"CStrPtr|STRINGS_EN|language_strings",
        "app/resources": ("translate",),
        "app/abi": ("translate_terminated",),
        "app/updates/mod": r"translate\(",
        "app/updates/content": r"translate\(|labels\[",
        "xp-core/i18n": r"CStrPtr|include!|lookup\(|as_ptr\(",
        "app/buttons": ("map_labels",),
        "app/files/device/paint": ("footer",),
        "app/transfer/paint": r"\btr\(|\bbytes\(|translate",
        "app/web_services": ("tr",),
        "app/library_list/session": ("label",),
        "app/dialog": ("translated_title",),
        "app/catalog/opds": ("tr",),
        "app/catalog/plugins/binding/screen": ("tr",),
    },
    "opds": {
        "src/activities/browser/OpdsBrowserNative.cpp": r"URL|RELEASE_KEY|VERSION|XP_OPDS_BROWSER",
        "app/catalog/opds": (
            r"\b(client|headers|account):|self\.(client|headers|account)|title|server_name|\.connect\("
        ),
        "app/catalog/shell": ("rows",),
        "app/resources": ("copy", "assign", "assign_parts"),
        "app/catalog/opds/details": r"shell\.rows|native::bytes|\.title",
        "app/catalog/opds/acquire": r"native::bytes",
        "app/catalog/opds/native": r"\bbytes\(",
        "app/catalog/opds/requests": r"self\.|account\.|server =",
    },
    "rows": {
        "settings/browser": r"passphrase_at\(|\.field\(|\.erase\(|replace_hash\(|xp_strings_",
        "src/OpdsBrowserStores.cpp": r"xp_strings_|uninitialized_move|destroy_at|deallocate",
    },
    "font": {
        "font_vector": r"release_bank\(|free\(|\.view\(",
        "font_vector/publisher": r"free\(|\.sources\(",
        "xp-shape/shared": r"\.free\(|from_raw_parts\(|Self::new\(",
    },
    "physical": {
        "src/util/FirmwareIdentity.h": r"FAMILY|PLUGIN_CAPABILITIES",
        "src/activities/plugins/PluginPhysical.cpp": (
            r"XP_PLUGIN_PHYSICAL|VERSION|FAMILY|CAPABILITIES"
        ),
        "src/activities/boot_sleep/StartupResources.cpp": r"XP_BOOT_VERSION",
        "plugin": r"\bROOTS\b",
    },
    "shared": {
        "xp-display/ssd1677": r"Lut::|self\.data|static Config",
        "xp-shape/service": r"Host|SharedFace::destroy",
        "xp-shape/list": r"allocate|free\(|self\.data",
        "src/WifiCredentialStore.cpp": r"lock|mutex",
        "src/RecentPhysical.cpp": r"lock|mutex",
        "src/FontShaping.cpp": r"lock|mutex",
        "src/activities/RustAppResources.cpp": r"\.fonts|AppTarget target|const fonts;",
        "src/main.cpp": r"\.ble\b|^GfxRenderer ",
        "settings/wifi": r"STATE\.|Guard::acquire|xp_wifi_lock",
        "settings/recent": r"ROWS\.|Lock::acquire",
        "settings/recent_io": r"xp_recent_mutex",
        "settings/browser": r"IDENTITY\.",
        "assets": r"IMAGE_STATE\.",
        "font_shape/device": r"ENGINE\.|xp_native_shape_lock",
        "app/mod": r"\bAPP\.",
        "app/abi": r"FontOwner",
        "ble_runtime": r"\b(MAIN|BINDINGS)\.",
        "ble_atomic": r"\.get\(\)",
        "lib/BlePageTurner/src/Runtime.cpp": r"__atomic_|xp_ble_init",
        "page_render/images": r"EXTRACTOR\.",
    },
    "markers": {
        "lib/GfxRenderer/PresentationSource.h": r"\bvisit\b",
        "src/components/PopupPresentation.cpp": r"mark\(|expected",
        "app/catalog/device/paint": r"xp_catalog_replay",
        "app/ko_settings/paint": r"xp_ko_settings_replay",
        "app/epub/manual_sync/paint": r"xp_manual_sync_replay",
        "app/scene/kept": r"xp_native_screen_mark",
        "app/home/bands": r"xp_home_replay",
        "app/popup": r"xp_splash_replay",
        "app/scene/list/publication": r"xp_recorded_list_replay",
        "app/epub/toolbar_bands": r"xp_toolbar_replay",
        "app/viewer/device/bands": r"WHITE|rows::white",
        "src/components/UiAppHelpers.h": r"pool\[|cell\.(load|store)",
        "app/epub/toolbar_bands/pending": r"\bours\b|baseline_release",
        "app/startup/replay/menu": r"let title|translation_key",
        "crust-platform/display_storage": ("translation_key",),
        "app/sleep_device/rows": r"replay as|xp_sleep_replay",
        "xp-ui/boot/sleep": r"==|!=",
    },
}


def selected(text, selector):
    if isinstance(selector, tuple):
        tokens, _, pairs = lex(text)
        for i, _, end in functions(tokens, pairs):
            if tokens[i + 1] in selector:
                yield " ".join(tokens[i:end + 1])
    else:
        pattern = re.compile(selector)
        for line in text.splitlines():
            if not line.lstrip().startswith("//") and pattern.search(line):
                yield " ".join(line.split())


def evidence(files, selectors):
    return "\n".join(
        f"{path} {line}"
        for path, selector in selectors.items()
        for line in selected(files.get(path, ""), selector)
    )


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()[:16]


def classify(site, reviewed):
    saved = reviewed.get((site.key, digest(site.evidence)))
    if saved:
        return saved
    if site.kind in ("loan", "cast") and short_source(site.evidence):
        return "shorter-lived"
    return "unreviewed"


def compare(files, reviewed, proofs):
    remaining = dict(reviewed)
    errors = []
    sites = list(collect(files))
    for site in sites:
        key = site.key, digest(site.evidence)
        if remaining.pop(key, None) is None:
            errors.append(f"{site.key}:{site.line} new or changed ({classify(site, {})})")
    errors.extend(f"{key} missing or changed" for key, _ in sorted(remaining))
    for group, expected in proofs.items():
        if digest(evidence(files, PROOFS[group])) != expected:
            errors.append(f"{group}: lender or use changed, review the classification")
    for path in sorted({s.path for s in sites if s.kind == "tag"}):
        if not path.startswith(("src/", "lib/")):
            for names in identical_tags(files[path]):
                errors.append(f"{path}: identical identity bodies: {', '.join(names)}")
    return sites, errors


# Comparison targets. The font_sd test is host-only but its handler is linked.
MARKERS = (
    "xp_font_glyph_miss", "xp_ffi::font_registry::family",
    "xp_ffi::page_render::gray::family", "xp_ffi::font_sd::miss",
    "xp_ko_settings_replay", "xp_catalog_replay", "xp_manual_sync_replay",
    "xp_recorded_list_replay", "OwnedPresentation::visit", "xp_toolbar_replay",
    "xp_home_replay", "xp_toolbar_baseline_release", "xp_sleep_replay",
    "xp_splash_replay",
)


def inspect_symbols(symbols, markers=MARKERS):
    addresses = defaultdict(set)
    seen = defaultdict(set)
    for address, name in symbols:
        addresses[address].add(name)
        normalized = re.sub(r"^xp_ffi\[[0-9a-f]+\]", "xp_ffi", name)
        for marker in markers:
            if normalized == marker or normalized.startswith(marker + "("):
                seen[marker].add(address)
    errors = []
    for marker in markers:
        if len(seen[marker]) != 1:
            errors.append(f"{marker}: expected one address, got {len(seen[marker])}")
    groups = {pc: sorted(names) for pc, names in addresses.items() if len(names) > 1}
    for pc, names in sorted(groups.items()):
        if any(pc in places for places in seen.values()):
            errors.append(f"{pc:#x}: shared identity: {', '.join(names)}")
    return seen, groups, errors


def linked(path, filt):
    from elftools.elf.elffile import ELFFile

    with path.open("rb") as f:
        table = ELFFile(f).get_section_by_name(".symtab")
        if table is None:
            raise ValueError(f"{path}: need the unstripped ELF")
        functions = [(s["st_value"], s.name) for s in table.iter_symbols()
                     if s["st_info"]["type"] == "STT_FUNC" and s.name
                     and s["st_shndx"] != "SHN_UNDEF" and s["st_value"] != 0]
    names = subprocess.run(
        [filt], input="".join(name + "\n" for _, name in functions),
        text=True, check=True, stdout=subprocess.PIPE,
    ).stdout.splitlines()
    symbols = [(pc, name) for (pc, _), name in zip(functions, names, strict=True)]
    seen, groups, errors = inspect_symbols(symbols)
    print(f"{path}: {len(symbols)} functions, {len(groups)} shared addresses")
    for name in MARKERS:
        print(name, *(hex(x) for x in sorted(seen[name])))
    for pc, names in sorted(groups.items()):
        print(f"{pc:#x}", *names)
    return errors


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--elf", action="append", type=Path, default=[])
    parser.add_argument("--cxxfilt", default="riscv32-esp-elf-c++filt")
    args = parser.parse_args()
    files = dict(sources(args.root))
    sites, errors = compare(files, REVIEWED, PROOF_HASHES)
    for site in sites:
        print(site.line, site.key, classify(site, REVIEWED), digest(site.evidence))
    for path in args.elf:
        try:
            errors.extend(linked(path, args.cxxfilt))
        except (OSError, ImportError, ValueError, subprocess.CalledProcessError) as err:
            parser.error(str(err))
    for error in errors:
        print(error, file=sys.stderr)
    print(f"{len(sites)} sites, {len(errors)} review errors")
    return int(bool(errors))


# The last column fingerprints the reviewed tokens, not line numbers.
# "adapter" returns a caller-selected lifetime, not necessarily permanent.
# "host" and safe returns are conservative controls. "review" denotes a
# remaining task/owner invariant. The short-lived loans require scoped use.
RECORDS = """\
xp-core/book/residual adapter bytes caller-bound 43928ec12d59782f
xp-core/book_io/txt loan escape table 4330394cd537db6d
xp-core/font/manager adapter name caller-bound 04ca356b7eb32f89
xp-core/font/registry adapter string caller-bound 995604b16341af24
xp-core/i18n Sync CStrPtr table e8811a388b18dd3d
xp-core/i18n loan bytes translation 42f80ddbebbfdb39
xp-core/i18n loan lookup translation c97e53d5fc2b343a
xp-core/i18n loan language_code translation 127d3851a057fd62
xp-core/library/text loan mapped table c41e76b27d514fd6
xp-core/opds/auth/mod loan method table 2e8358e000f6271d
xp-core/sdfont/pool adapter ctext caller-bound 32509e8df911a2a4
xp-core/section/mod loan widths table 1d68f2d4be76633f
xp-core/web_wire/response loan reason table 97dc3b3642a022b1
xp-display/ssd1677 Sync Config table 66a4f5274b7796b8
app/abi Send FontOwner C-static-review 2b13814003312b2b
app/abi Sync FontOwner C-static-review 2a337f2b042aebe8
app/catalog/details/page/replay adapter bytes caller-bound b1b0064d6284ae44
app/catalog/opds/native Sync Physical C-static 92886e1e6c054ce4
app/catalog/opds/native loan bytes mixed cf472bb5ab3f0002
app/catalog/opds/native loan implicit_version C-static 7e227b20b0014059
app/catalog/opds/requests loan headers shorter-lived 83e2b4cd7cec641b
app/catalog/opds/requests cast headers shorter-lived 00989dc888bdda2d
app/catalog/opds/requests loan configure shorter-lived 1f8d1b4be01ed329
app/catalog/opds/requests cast configure shorter-lived 63798c07113c7ce1
app/catalog/opds loan tr_bytes translation 77c2da89c8898700
app/catalog/opds cast connect shorter-lived ec4d0dee24ace6bb
app/catalog/plugin_physical Sync Physical C-static 8669afcf505f7ae6
app/catalog/plugins/binding/device loan identity C-static 12c6ff09b6c77a75
app/catalog/plugins/binding/screen loan tr_bytes translation 96caf7cbb25cf555
app/catalog/shell loan translate translation 8103e52aeb2f4cbe
app/catalog/tests cast details_description_stays_open_and_only_confirmation_acquires host daa23ab75cd1c116
app/epub/book_owner/observer Sync Observer host 83e4eb5744b1f80a
app/epub/book_owner/package/diagnostics loan xml_error table 6ddde7c57128ea95
app/epub/book_owner/protection/book loan message table 69e4c8ecd3721d07
app/epub/book_owner/reference Sync FixtureCalls host 945fa27fa7e290fb
app/epub/book_owner/txt loan tag table 5de48bfd662cd964
app/epub/children/definition_plain adapter begin caller-bound abc011de081b457a
app/epub/children/definition_session_tests loan events host 514a2a5491cc2512
app/epub/children/definition_session_tests loan mem_take host fd767cd0ed873cf7
app/epub/children/toolbar_owner/poll_lite_tests tag note_lock host 14858ab4a6e59f8e
app/epub/children/toolbar_owner/poll_lite_tests tag note_unlock host 174a37e5aad0787c
app/epub/manual_sync loan control_name table fc5a2c93432a138c
app/epub/progress_mapping/mod adapter span caller-bound 917c2167bd2fe6c3
app/epub/toolbar_bands/pending tag pending function-address 19c4ed9e58c4cbb3
app/epub/toolbar_bands tag previous_receipt function-address cbf0000968a2e4cc
app/exchange adapter bytes caller-bound bcc01a2c5653e8fe
app/files/device/paint loan label translation ddee03984fa67bd6
app/files/device/paint loan bytes translation a4731f02b3d63751
app/files/tests/presenter cast band_refusal_falls_back_only_on_buffered_boards host 4b7f1d7c0d864ef7
app/home/bands tag current function-address 591904a89f6d49fb
app/home cast publish_once_after_all_covers_close_and_the_model_is_loaded host 971683a5d165ec9f
app/koreader_view/replay tag matches function-address 2f96fb452ea615ab
app/library_list/session/rows loan translated translation 4160efd102edd8ed
app/mod Sync Storage tasks-review 0625b8287dc111b4
app/result adapter bytes caller-bound 9c1de4345d9255ff
app/scene/kept tag from function-address 979604134cabd618
app/scene/list/leaves adapter terminated caller-bound 021e50fffaa48aaf
app/session_name loan name table 69cbd8acdca4d512
app/scene/list/publication tag loan function-address bfc877ffb37e004f
app/scene/list_host loan translate translation 76d1ab9b72287678
app/sleep_device/rows tag identity function-address df6b1202a03860f2
app/sleep_device/rows tag displayed function-address 8960ae0f46a39481
app/startup loan version C-static f14107fd32184320
app/transfer/paint loan bytes translation 6475dbb477af7552
app/updates/content loan label translation 5a0b3500df56121d
app/updates/fonts loan fetch translation b3c0a252cf532703
app/updates/mod loan name table b9e7a22145b0e28e
app/updates/mod loan translate translation dabfb26a4356fc29
app/usb loan paint table b6ff8c99daaadaac
app/viewer/cover loan temporary table a1f52a9bbf314218
app/viewer/cover loan destination table 1e841aa2a45e1a70
app/viewer/device/bands Sync Blank table 3298410c7d80a3a2
app/viewer/device/bands tag transfer static-address dbab832c31f84a73
assets Sync ImageState tasks-review 9a03b19a4e6f545a
assets Sync ImageObserver host 3653ed4790956230
bidi adapter bytes caller-bound a7c8a873404185bd
ble_atomic Sync AtomicU8 atomic 6b1c692023481465
ble_runtime/log loan action table cfca8260623b980a
ble_runtime/log loan edge table 6f0642ebf6ff60e3
ble_runtime Sync BoundServices startup-review 468eb1dc4197a286
ble_runtime Sync MainState loop-review ab6b1b0aa7b455fb
book_io adapter bytes caller-bound 67c45369033cda03
book_policy loan entity table ea4315ac27776d02
css adapter bytes caller-bound 9c1a193e5cc28d27
dictionary/mod adapter bytes caller-bound 93aa0233daf0f1f0
display/retained adapter data caller-bound 7dbfbcae907d0cab
display/ssd1677 adapter optional caller-bound 1b4bafbf391df1eb
display/ultrachip adapter data caller-bound f82854259dfb9a78
font_registry tag observe_ui function-address 85777fdec8372fc3
font_sd adapter bytes caller-bound 8e81e732c2a7d1f7
font_sd tag is_native_test_face host 29e2eaff88930389
font_shape/device Sync Engine lock 07e66184e90e2d22
font_shape tag shape function-address 9dbcc24a3fef35dc
font_vector/publisher loan sources shorter-lived 3b3c11f957f01400
font_vector/publisher loan sources shorter-lived 716790e50073356a
font_vector loan view shorter-lived d5b56ab513e88082
http_transfer/abi adapter slice caller-bound 377f58c525615fbf
image adapter bytes caller-bound 105e91d3ca994292
library adapter bytes caller-bound 93aa0233daf0f1f0
ota adapter bytes caller-bound 25d873a66ac318bc
page_render/gray tag shaping_provider function-address 85777fdec8372fc3
page_render/images Sync Extractor tasks-review a9ff86d49f91490c
page_render/images Sync TestSource host 8126bb9b0dd303b0
para adapter para_span caller-bound 25d39020870234e4
pkg adapter bytes caller-bound f079c69f2021d9f9
plugin/catalog/discovery loan root table 1a1c97711c3b25f5
plugin/catalog/tests cast poll_published_before_io_and_adopts_only_after_save host 6e162f3e834f4b8e
plugin Sync Roots table d2b6d3af0836dd51
plugin adapter bytes caller-bound 43928ec12d59782f
sdfont adapter bytes caller-bound 122e233f077cc8e1
section adapter bytes caller-bound 5f55f03d6bde5afd
settings/browser Sync Shared loop-review a25476edbb807042
settings/browser loan passphrase_at shorter-lived c50cd65927a5b643
settings/document adapter slice caller-bound b06ec94fda09bebb
settings/opds adapter slice caller-bound f8efc01494451fc4
settings/recent Sync Shared lock-review 43287c60fc5a9d03
settings/sync adapter text caller-bound 819156b75596f7b8
settings/wifi Sync Shared lock 372b1fd07f3d8f58
settings/wire adapter key caller-bound 2b1072a391141542
settings loan path table c1fb1040800422db
settings loan fields table e9fdf85a6f0eb00e
sync/client adapter view caller-bound 33e2c564f34067fd
sync/protocol loan error_string table 8e559ae687b32d09
sync adapter bytes caller-bound bcc01a2c5653e8fe
textm adapter bytes caller-bound ea9f90a007e6bb90
textm tag resolve_glyph host e42da127cd44d76f
textm tag xp_ui_plan_text function-address ef8f643fd807c5b2
web/jobs loan name table 8aba0c1be57dd8b5
web/rpc loan allocate forwarded 860ec65af06844e3
web adapter bytes caller-bound 510f2556976777cf
web_jobs/dav loan mime table 3b1b68db24ba7608
web_jobs/request loan mime table b79c942aa2f4d490
xtc adapter bytes caller-bound 67c45369033cda03
zip adapter input caller-bound 6dda2d36ed0f59c7
xp-layout/chapter/backend adapter bytes caller-bound a27ba87b74fd4c7d
xp-layout/chapter/services adapter span_bytes caller-bound ff14f1e5c8aa5d26
xp-layout/hyphen/data loan trie table 98df70960d566cc8
xp-shape/list Send List owned 2a4bb4fedb1d5846
xp-shape/list Sync List owned 76b690623b8f0a24
xp-shape/service Send Shaping owned-review 88a9ab7ffc48bad4
xp-shape/shared loan from_layout_font shorter-lived b2db4da66bc6bbfa
xp-shape/shared cast from_file shorter-lived 73f268d350f04190
xp-ui/catalog/presentation tag build payload 8832eb985385ac1e
xp-ui/catalog/presentation tag commit payload f0e9e789ede8838a
xp-ui/keyboard adapter bytes caller-bound 9db64ccc65213330
xp-ui/keyboard_view loan translated translation 262f16a43b983762
xp-ui/network/wifi_owner/view loan bytes translation 8776012ea6e15c83
crust-settings/clock loan log table 02583862662ff5d2
crust-settings/store/mod loan name table 914349a5f3c25c6a
crust-settings/store/mod loan terminated table 51d2f6b6e0553828
settings/table loan key table 761fe589fc4dbb7f
settings/table loan published C-static c3ec4d0ba91a59eb
crust-settings/clock/zones loan text table 78f4af3f21ef7cdf
crust-settings/clock/zones loan name table 5ba9faf62af8687a
crust-settings/menu loan log table ba948a04468116b2
xp-ui/settings/table/record adapter text caller-bound b44b6f82e1ac53ee
src/components/UiAppHelpers.h tag pool static-address a7d5c334eebff521
lib/GfxRenderer/GfxRenderer.h tag replay function-address 8bce7ad455b7d112
lib/GfxRenderer/PresentationSource.h tag replay function-address 1a08921f8aeea2b5
"""
REVIEWED = {}
for record in RECORDS.splitlines():
    key, category, fingerprint = record.rsplit(" ", 2)
    REVIEWED[key, fingerprint] = category

PROOF_HASHES = {
    "translation": "1417cbd36281494c",
    "opds": "b33ae9a80a987bcb",
    "rows": "46f56815dfc4c0ef",
    "font": "2e57bd3bd32c8e74",
    "physical": "878ad4ce13925261",
    "shared": "f07eb417fed19883",
    "markers": "9ebb56ce99d3cdc6",
}


if __name__ == "__main__":
    sys.exit(main())
