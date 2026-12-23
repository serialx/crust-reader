"""Task routes of the XTC chapter picker on the linked X3 image.

The picker is not in the historical route list. Start from its Rust
methods, find every task prefix, and join the stored label, paint and
refresh callbacks. Each binding needs a linked call at the named source
line. A missing one stops the audit.
"""

from linked import require
import replay_owners as owners
from screen_stack import Image

GROUP = "XtcChapters"
SLOT = GROUP + ".PresentationSource.replay"
OWNER = "<xp_ffi::app::epub::xtc::chapters::Chapters>::"
REPLAY = "xp_ffi::app::epub::xtc::chapters::replay::"
METHODS = ("enter", "input", "render")
SERVICE = "<xp_ffi::app::App as xp_ui::app::Services<xp_ffi::app::Owner>>::"
ANON = "(anonymous namespace)::"


def released(image, one):
    """Frames given back before the jump to the next step of a delivery.

    The replay export, the shared entry and prepareXtcChapters only pass
    registers on. Drop such a caller when the CFA is back at sp+0 at every
    jump, as screen_stack.py does. Otherwise it stays charged.
    """
    entry, prepare = "xp_native_simple_band_prepare", one("prepareXtcChapters(")
    for a, b in ((owners.CHAPTERS, REPLAY + "deliver"), (entry, prepare), (prepare, one("deliverXtcChapters("))):
        image.edge(a, b)
        image.prove_restored(a, b)
    return [dict(caller=a, callee=b, sites=sites) for (a, b), sites in sorted(image.restored.items())]


class Routes:
    """Edges of the native list service, its labels and the Rust frame."""

    def __init__(self, direct, one):
        self.one = one
        self.direct = direct
        frame = ANON + "ChapterLabels::"
        end = "::_FUN(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)"
        self.freeze = one(frame + "freeze(")
        self.text = one(frame + "text(")
        self.valid = one(frame + "paint()", "::_FUN(void*, unsigned long, unsigned long)")
        self.paint = one(frame + "paint()", end)
        self.describe = one(frame + "describe(")
        self.leaf = one(frame + "describe(", "SleepListLeaf const&)")
        self.hint = one(frame + "describe(", end)
        self.prepare = one("prepareXtcChapters(")
        self.install = one("installXtcChapters(")
        self.deliver = one("deliverXtcChapters(")
        self.copy = one("captureSleepList(")
        require({self.install, self.deliver} <= direct[self.prepare], "Missing XTC chapter preparation or delivery")

    def bind(self, edge, refresh):
        one = self.one
        plan = "ListBandPresentation.cpp"
        validate = one("ListBandPresentation::recordList(", "::_FUN(void*, unsigned long, unsigned long)")
        stamp = one("ListBandPresentation::stamp(")
        edge(GROUP, "xp_ui_plan_scene", validate, "ui_plan.rs:1558")
        edge(GROUP, validate, self.valid, plan + ":479")
        edge(GROUP, one("captureListOperands("), self.describe, "SleepListSource.cpp:111")
        edge(GROUP, one("freezeListLeaf("), self.leaf, "SleepListSource.cpp:188")
        edge(GROUP, stamp, self.paint, plan + ":133")
        edge(GROUP, stamp, self.hint, plan + ":133")
        for caller in (self.freeze, self.valid, self.paint, self.describe):
            require(self.text in self.direct[caller], f"Missing XTC chapter label in {caller}")
        edge(GROUP, self.text, OWNER + "label", "XtcPhysical.cpp:")
        self.refresh = OWNER + "present"
        edge(GROUP, self.refresh, refresh, "chapters/replay.rs:")
        edge(GROUP, OWNER + "render", one(ANON + "chapters(XpUiXtcLayout*"), "chapters.rs:")

    def entries(self):
        for name in METHODS:
            require(OWNER + name in self.direct, f"Missing XTC chapter {name}")
        # exit() is inlined in the shared service. Keep the service frame.
        leaving = "xp_native_menu_forget"
        require(leaving in self.direct[SERVICE + "exit"], "Missing XTC chapter exit")
        return {**{name: OWNER + name for name in METHODS}, "exit": leaving}

    def outgoing(self, slot, n, children, repeat):
        """Remove only the arms that one request cannot reach."""
        if n == self.prepare:
            # replay.rs:binding leaves delivery null for a draw. Only the
            # stored export sets it, and then nothing is installed.
            return {self.deliver} if slot == SLOT else children - {self.deliver}
        if n == self.deliver:
            # XtcPhysical.cpp:deliverXtcChapters returns after either form.
            return {self.copy} if repeat else children - {self.copy}
        return children


def routes(paths, entries, behind, size, feed):
    """Join each task prefix to its deepest direct tail and the live refresh."""
    result = []
    for name, entry in entries.items():
        for task, prefix in sorted(set(paths[entry])):
            if name == "exit" and prefix[-2] != SERVICE + "exit":
                continue
            tail, extra = behind(GROUP + "." + name, None)[None]
            result.append(dict(name=name, task=task, chain=prefix[:-1] + tail, extra=extra,
                               total=size(prefix[:-1] + tail) + extra))
            if name == "render":
                chain = prefix[:-1] + feed
                result.append(dict(name="refresh", task=task, chain=chain, extra=0, total=size(chain)))
    for name in (*entries, "refresh"):
        require(any(r["name"] == name for r in result), f"No task route for XTC chapter {name}")
    return result


def summary(rows):
    best = {}
    for row in rows:
        key = row["task"] + "/" + row["name"]
        if key not in best or row["total"] > best[key]["total"]:
            best[key] = row
    return best


def budgets(report, limits):
    """One row per task and route, and those above the ordinary limits."""
    peaks = {name: row["total"] for name, row in summary(report["routes"]).items()}
    lines = [("xtc-chapters/" + name, total, limits[name.split("/")[0]]) for name, total in sorted(peaks.items())]
    return lines, [line for line in lines if line[1] > line[2]]
