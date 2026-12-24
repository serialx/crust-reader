"""The route list of the comparison image (XP_FBF_COMPARE, Rust feature simple-band-compare).

That build leaves out the stored list popup, and it paints its simple screens with
scene::simple::try_paint and a buffered painter in place of a recorded list. The routes
below name code that the build does not contain. Each group is proved absent on the ELF,
so a route that comes back or a new missing route stops the audit.
"""

import json
import re

POPUP = "<xp_ffi::app::epub::EpubSession>::present_list_popup"
BAND = "xp_native_simple_band_prepare"
MODES = "<xp_ffi::app::network_modes::NativeHost as xp_ui::network::modes_owner::Host>::paint"
MODES_CPP = "NetworkModeSelectionActivity::paint(XpUiCommand const&, XpUiRect)"
MODES_RECORDER = "xp_ffi::app::startup::replay::menu::present"
TRY = "xp_ffi::app::scene::simple::try_paint"
PAINT = "xp_ffi::app::scene::paint"
TRANSFER = "xp_ffi::app::transfer::paint::prepare"
WEB_BANDS = "render-bands"
# The screens of list_frame.SCREENS that paint through TRY here. Their recorders are not linked.
# list_frame.headers compares this list with the image, and screen_stack.capture has their header.
UNRECORDED = frozenset(("Transfer", "KoSettings", "ManualSync", "Catalog", "Menu", "Wifi", "Message", "Crash", "Qr",
                        "Dialog", "Keyboard"))
KEYS = "xp_ui::keyboard::owner::PaintResources<xp_ffi::app::keyboard::NativeHost>"
KEYBOARD = "<xp_ffi::app::keyboard::NativeHost as xp_ui::keyboard::owner::Host>::paint"
KEYBOARD_PAINT = KEYBOARD + "::paint::<" + KEYS + ">"
KEYBOARD_CALLS = ("xp_keyboard_chrome", "xp_ffi::app::keyboard::paint::key", "xp_ffi::app::text_paint::paint")
RECORDER = "xp_ffi::app::keyboard::replay::"

GUARDED = "--guarded-emit"


def _guarded(*names):
    return {n + end for n in names for end in ("", GUARDED)}


# option_popup.rs:450 compiles the stored popup out.
POPUPS = {f"owned-{owner}-popup-theme" for owner in ("menu", "clippings")} | _guarded(
    "o5a-physical-8-popup_process_render",
    *(f"owned-{owner}-popup-{line}-glyph-error" for owner in ("menu", "clippings")
      for line in ("button", "wrapped-1", "wrapped-2")))
# The frozen routes go through these C++ painters to BaseTheme::drawHeader. The release image records
# both headers in Rust (MODES_RECORDER and app/keyboard/replay.rs). The comparison build has no such
# recorder and the painters have no header left: scene/simple.rs:resource sends the header to the
# screen chrome of the capture, and screen_stack.capture follows it there.
CHROME_CPP = "KeyboardEntryActivity::paintChrome("
CHROME_SLOTS = {16: "drawButtonHints", 20: "drawSideButtonHints"}  # Theme table offsets. drawHeader is at 24.
BANDS = {"mode-chrome-f3c6a597-0", "rust-keyboardentry-header"}
RETIRED = POPUPS | BANDS


def absent_header(chain, functions):
    """A frozen header through a C++ painter, in the comparison image only."""
    return TRY in functions and any(
        a.startswith((MODES_CPP, CHROME_CPP)) and b.startswith("BaseTheme::drawHeader(")
        for a, b in zip(chain, chain[1:]))


def chrome_calls(blocks):
    """Each theme call of the keyboard chrome loads one of the two hint painters from the theme table."""
    from screen_stack import table_call
    name, = (n for n in blocks if n.startswith(CHROME_CPP))
    if "::drawHeader(" in blocks[name]:
        raise ValueError(f"{name} calls a header")
    lines = blocks[name].splitlines()
    calls = [table_call(lines, i, m[1]) for i, line in enumerate(lines)
             if (m := re.search(r"\s(?:jalr|jr)\s+(?!ra\b)(\w+)$", line))]
    if sorted(slot for slot, _ in calls) != sorted(CHROME_SLOTS):
        raise ValueError(f"{name} makes other theme calls: {calls}")
    return {CHROME_SLOTS[slot]: evidence for slot, evidence in calls}


def simple_caller(caller, blocks):
    """Show that this painter uses the comparison capture and its buffered fallback only."""
    code = blocks[caller]
    for target in (TRY, PAINT):
        if f"<{target}>" not in code:
            raise ValueError(f"{caller} does not call {target}")
    if any(f"<{name}>" in code for name in (BAND, MODES_RECORDER)) or RECORDER in code:
        raise ValueError(f"{caller} records bands in the comparison image")
    return [line.strip() for line in code.splitlines() if line.endswith((f"<{TRY}>", f"<{PAINT}>"))]


def retire(routes, by_name, blocks):
    """Remove the listed routes. Return the evidence for each one."""
    for name in (POPUP, MODES_CPP, MODES_RECORDER):
        if name in by_name:
            raise ValueError(f"{name} is linked in the comparison image")
    popups = {name for name, row in routes.items() if POPUP in row["segments"]}
    bands = {name for name, row in routes.items() if absent_header(row["segments"], by_name)}
    for title, found, listed in (("popup", popups, POPUPS), ("band", bands, BANDS)):
        if found != listed:
            raise ValueError(f"comparison {title} routes: new {sorted(found - listed)}, gone {sorted(listed - found)}")
    proof = {name: dict(absent=POPUP) for name in sorted(popups)}
    proof["mode-chrome-f3c6a597-0"] = dict(absent=[MODES_CPP, MODES_RECORDER], caller=MODES,
                                           sites=simple_caller(MODES, blocks))
    proof["rust-keyboardentry-header"] = dict(chrome=chrome_calls(blocks), **direct_keyboard(by_name, blocks))
    for name in proof:
        del routes[name]
    return proof


def direct_keyboard(functions, blocks):
    """The keyboard has no recorder. Its buffered painter draws the keys, the footer and the texts itself."""
    recorder = sorted(n for n in functions if RECORDER in n)
    if recorder:
        raise ValueError(f"keyboard recorder in the comparison image: {recorder}")
    sites = simple_caller(KEYBOARD + "::<" + KEYS + ">", blocks)
    if f"<{KEYBOARD_PAINT}>" not in blocks[KEYBOARD + "::<" + KEYS + ">"]:
        raise ValueError("the keyboard does not bind its painter")
    for target in KEYBOARD_CALLS:
        if f"<{target}>" not in blocks[KEYBOARD_PAINT]:
            raise ValueError(f"{KEYBOARD_PAINT} does not call {target}")
    return dict(caller=KEYBOARD, sites=sites, painter=KEYBOARD_PAINT, calls=list(KEYBOARD_CALLS))


def web_bands(blocks):
    """Transfer has no recorded bands here either."""
    return dict(caller=TRANSFER, sites=simple_caller(TRANSFER, blocks))


def summarize(out):
    """The result of a comparison image. Stored replays are qualified on the shipped image only.

    replay.py binds the replay slots of screens that this build compiles out, such as xp_crash_replay.
    """
    screen = json.loads((out / "simple-screen-stack.json").read_text())
    routes = json.loads((out / "stack/candidate/default/selected-production-chains.json").read_text())
    sleep = json.loads((out / "sleep-continuations.json").read_text())
    if not screen["elf"] == routes["elf_sha256"] == sleep["elf"] or screen["mode"] != "compare":
        raise ValueError("mixed comparison reports")
    summary = dict(elf=screen["elf"], mode="compare", routes=len(routes["routes"]), retired=sorted(RETIRED),
                   continuations=sum(map(len, sleep["rows"].values())), screen_routes=len(screen["routes"]),
                   maxima=screen["maxima"], failures=screen["failures"], replay="not qualified in this build")
    (out / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(f"{summary['routes']} routes, {len(RETIRED)} not in this build, {summary['continuations']} sleep continuations, "
          f"{summary['screen_routes']} screen routes, {len(summary['failures'])} failures; stored replays not qualified")
    return summary
