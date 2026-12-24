"""Task routes of the XTC chapter picker on the linked X3 image.

The picker is not in the historical route list. Start from its Rust
methods, find every task prefix, and join the stored label and refresh
callbacks. The frame of the list and its sleep copy are in list_frame.py. Each binding needs a linked call at the named source
line. A missing one stops the audit.
"""

from linked import require
import list_frame
import replay_owners as owners

GROUP = "XtcChapters"
OWNER = "<xp_ffi::app::epub::xtc::chapters::Chapters>::"
REPLAY = "xp_ffi::app::epub::xtc::chapters::replay::"
TEXT = "<xp_ffi::app::epub::xtc::chapters::Frame>::text"
METHODS = ("enter", "input", "render")
SERVICE = "<xp_ffi::app::App as xp_ui::app::Services<xp_ffi::app::Owner>>::"
ANON = "(anonymous namespace)::"


class Routes:
    """The label and refresh callbacks of the list. list_frame.py follows its frame and its copy."""

    def __init__(self, direct, one):
        self.direct, self.one = direct, one
        self.refresh = OWNER + "present"
        for a, b in ((owners.CHAPTERS, REPLAY + "deliver"), (REPLAY + "deliver", list_frame.REPLAY),
                     (owners.CHAPTERS, REPLAY + "copy"), (self.refresh, list_frame.PREPARE),
                     (REPLAY + "valid", TEXT), (REPLAY + "resource", TEXT)):
            require(b in direct[a], f"Changed XTC chapter list: {a} -> {b}")
        # The compiler can put described() into its only caller.
        copies = (list_frame.SLEEP + "described", list_frame.CAPTURE)
        require(any(n.startswith(copies) for n in direct[REPLAY + "copy"]),
                "Changed sleep copy of the XTC chapter list")

    def bind(self, edge, refresh):
        for caller in (TEXT, REPLAY + "copy::{closure#0}"):
            edge(GROUP, caller, OWNER + "label", "chapters/replay.rs:")
        edge(GROUP, self.refresh, refresh, "chapters/replay.rs:")
        edge(GROUP, OWNER + "render", self.one(ANON + "chapters(XpUiXtcLayout*"), "chapters.rs:")

    def entries(self):
        for name in METHODS:
            require(OWNER + name in self.direct, f"Missing XTC chapter {name}")
        # exit() is inlined in the shared service. Keep the service frame.
        leaving = "xp_native_menu_forget"
        require(leaving in self.direct[SERVICE + "exit"], "Missing XTC chapter exit")
        return {**{name: OWNER + name for name in METHODS}, "exit": leaving}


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
