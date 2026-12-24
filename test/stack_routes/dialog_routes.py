"""The parent below a floating dialog on the X3.

startup/replay/dialog.rs records the interval dialog over a settings list and the
percent dialog over the EPUB page. It copies the suspended parent first, then the
dialog over it. list_frame.py follows the dialog and its own copy (BELOW), and the copy
of a list. This module gives both parents, and the first paint, which copies one too.
"""

from linked import require
import replay_reader as reader

CAPTURE = "xp_ffi::app::startup::replay::dialog::capture_parent"
UNDERLAY = "xp_native_dialog_underlay"
LIST = "xp_recorded_list_capture"  # settings/painted/recorded.rs. It takes the same copy as the replay.
PERCENT = "<xp_ffi::app::epub::children::owned::Percent>::"  # The only dialog over a page.


class Routes:
    """Both parents of a dialog."""

    def __init__(self, direct, one):
        self.glue = one("RustActivityAdapter::captureDialogUnderlay(")
        require(self.glue in direct[UNDERLAY] and UNDERLAY in direct[CAPTURE] and direct[self.glue] == {LIST},
                "Changed parent of a dialog")

    def bind(self, edge, page):
        """Bind the percent dialog with its page, and collect the rows of both parents."""
        require(page, "A percent dialog needs the EPUB page")
        edge("Dialog", CAPTURE, reader.ROOT, "epub/children/percent.rs:476")
        self.base = page

    def entries(self):
        """Direct entries, which are not stored slots, for replay.py: behind."""
        return {"RecordedList.parent": LIST}

    def parents(self, behind, rebuild):
        """Continue below the dialog into its parent, once per kind of row.

        A capture takes the parent first and prepares it at once, so its pixels
        are ready when the dialog asks for them. Only a later sleep picture,
        which starts at the prepare of the finished copy, builds both again.
        The rows of a list are the rows of its copy (list_frame.py: Copies.endings).
        """
        def deepest(slot):
            return behind(slot, None, True)[None]

        nested = {LIST: {None: deepest("RecordedList.parent")},
                  reader.ROOT: {None: deepest("EpubPage.PresentationSource.replay")}}
        for name in sorted(set().union(*reader.ROWS.values())):
            ready = name in reader.ROWS["prepare"] and not rebuild
            nested[name] = {None: ((name,), 0) if ready else deepest(reader.ROW_SLOTS[name])}
        return nested

    def painting(self, writers, behind, size):
        """The first paint copies the parent below the dialog."""
        found = set()
        for task, path in sorted(set(writers)):
            page = any(n.startswith(PERCENT) for n in path)
            tail, extra = behind("EpubPage.PresentationSource.replay" if page else "RecordedList.parent", None, True)[None]
            tail = tail if page else (UNDERLAY, self.glue, *tail)
            found.add(page)
            yield dict(task=task, prefix=path, pc=None, kind="parent", tail=tail, extra=extra,
                       total=size(path + tail) + extra)
        require(found == {True, False}, "Missing first paint of a floating dialog")


def join(report, rows, group="dialog"):
    """Add the detached rows of one group to the measured routes and their maxima."""
    known = {(tuple(t["chain"]), t["extra"]): i for i, t in enumerate(report["tails"])}
    for row in rows:
        ending = row["tail"], row["extra"]
        if ending not in known:
            known[ending] = len(report["tails"])
            report["tails"].append(dict(chain=row["tail"], extra=row["extra"]))
        target = f"{group} rows: " + row["kind"]
        value = dict(total=row["total"], tail=known[ending])
        report["routes"].append(dict(task=row["task"], prefix=row["prefix"], pc=row["pc"], total=row["total"],
                                     dispatch_depth=len(row["prefix"]), targets={target: value}))
        key = row["task"] + "/" + target
        if row["total"] > report["maxima"].get(key, dict(total=-1))["total"]:
            report["maxima"][key] = dict(value, task=row["task"], prefix=row["prefix"], pc=row["pc"])
