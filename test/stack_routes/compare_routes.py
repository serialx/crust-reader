"""The route list of the comparison image (XP_FBF_COMPARE, Rust feature simple-band-compare).

That build leaves out the stored list popup and prepares its simple screens with
scene::simple::try_paint in place of xp_native_simple_band_prepare. The routes below
name code that the build does not contain. Each group is proved absent on the ELF, so
a route that comes back or a new missing route stops the audit.
"""

import json

POPUP = "<xp_ffi::app::epub::EpubSession>::present_list_popup"
BAND = "xp_native_simple_band_prepare"
TRY = "xp_ffi::app::scene::simple::try_paint"
PAINT = "xp_ffi::app::scene::paint"
TRANSFER = "xp_ffi::app::transfer::paint::prepare"
WEB_BANDS = "render-bands"
VIEW = "xp_ui::utility::owner::labels::View<xp_ffi::app::dialog::NativeHost>"
HOST = "<xp_ffi::app::dialog::NativeHost as xp_ui::utility::owner::Host>::paint"
DIALOG = (HOST + "::paint::<" + VIEW + ">", "xp_ffi::app::dialog::paint::<" + VIEW + ">")

GUARDED = "--guarded-emit"


def _guarded(*names):
    return {n + end for n in names for end in ("", GUARDED)}


# option_popup.rs:379 compiles the stored popup out.
POPUPS = {f"owned-{owner}-popup-theme" for owner in ("menu", "clippings")} | _guarded(
    "o5a-physical-8-popup_process_render",
    *(f"owned-{owner}-popup-{line}-glyph-error" for owner in ("menu", "clippings")
      for line in ("button", "wrapped-1", "wrapped-2")))
# keyboard.rs and network_modes.rs record no bands. screen_stack.capture follows their headers and keys.
BANDS = {"rust-keyboardentry-header", "mode-chrome-f3c6a597-0"} | {
    f"rust-keyboard-sdk-key-{part}-sd-{end}" for part in ("measure", "truncate") for end in ("open", "read")
} | _guarded("rust-keyboard-sdk-key-text-error", *(f"rust-keyboard-sdk-key-{part}-sd-error" for part in ("measure", "truncate")))
RETIRED = POPUPS | BANDS


def simple_caller(caller, blocks):
    """Show that this painter uses the comparison capture and its buffered fallback only."""
    code = blocks[caller]
    for target in (TRY, PAINT):
        if f"<{target}>" not in code:
            raise ValueError(f"{caller} does not call {target}")
    if f"<{BAND}>" in code:
        raise ValueError(f"{caller} records bands in the comparison image")
    return [line.strip() for line in code.splitlines() if line.endswith((f"<{TRY}>", f"<{PAINT}>"))]


def retire(routes, by_name, blocks):
    """Remove the listed routes. Return the evidence for each one."""
    if POPUP in by_name:
        raise ValueError(f"{POPUP} is linked in the comparison image")
    popups = {name for name, row in routes.items() if POPUP in row["segments"]}
    bands = {}
    for name, row in routes.items():
        chain = row["segments"]
        if BAND in chain:
            caller = chain[chain.index(BAND) - 1]
            if f"<{TRY}>" in blocks.get(caller, ""):
                bands[name] = caller
    for title, found, listed in (("popup", popups, POPUPS), ("band", set(bands), BANDS)):
        if found != listed:
            raise ValueError(f"comparison {title} routes: new {sorted(found - listed)}, gone {sorted(listed - found)}")
    proof = {name: dict(absent=POPUP) for name in sorted(popups)}
    for name, caller in sorted(bands.items()):
        proof[name] = dict(caller=caller, sites=simple_caller(caller, blocks))
    for name in proof:
        del routes[name]
    return proof


def rebind_dialog(routes, attestations, blocks):
    """Both dialog painters stay linked here, but their resource callback has its own name."""
    old, new = DIALOG
    owner = HOST + "::<" + VIEW + ">"
    if old in blocks or new not in blocks:
        raise ValueError("unexpected dialog callback in the comparison image")
    sites = [line.strip() for line in blocks[owner].splitlines() if line.endswith(f"<{new}>")]
    if not sites:
        raise ValueError(f"{owner} does not bind {new}")
    renamed = []
    for name, row in routes.items():
        if old in row["segments"]:
            row["segments"] = [new if step == old else step for step in row["segments"]]
            renamed.append(name)
    if not renamed:
        raise ValueError("no route uses the dialog callback")
    for edge in list(attestations):
        if old in (edge["caller"], edge["callee"]):
            attestations.append(dict(edge, **{k: new for k in ("caller", "callee") if edge[k] == old}))
    return dict(callback=new, sites=sites, routes=sorted(renamed))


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
