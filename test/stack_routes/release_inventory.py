"""Report qualified gh_release totals on the same keys as paired_release.

This uses the measured image for both sides of the inventory and never
projects a default route. A reported ratchet failure remains a finding.
"""

from collections import Counter
import json

import paired_release as paired

RESERVES = {"loop": 2048, "render": 1536}


class Measured(paired.Pair):
    def __init__(self, model):
        super().__init__(model, model)

    def walk(self, task, path, restore=False):
        # All costs come from this ELF's replay/screen/physical audit.
        # Only collect the roots for the indirect-site inventory.
        self.a.seeds[task].update(path)
        return paired.Change()


def check_bounds(rows, unresolved):
    paired.require(not unresolved, f"Unresolved release edges: {unresolved[:3]}")
    # A route can exceed its own ceiling while both tasks still have room.
    for row in rows:
        paired.require(row.release <= row.limit,
                       f"{row.task}/{row.key}: {row.release} B exceeds {row.limit} B")
        paired.require(row.left >= RESERVES[row.task],
                       f"{row.task}/{row.key}: {row.left} B left, need {RESERVES[row.task]} B")


def report(out):
    model = paired.Model(out)
    pair = Measured(model)
    summary = model.load("summary")
    folder = out / "release"
    folder.mkdir(exist_ok=True)
    rows, missing = paired.inventory_rows(pair, folder, summary)
    paired.require(not missing, f"Unconfirmed measured limits: {missing}")
    # The linked walk can insert frames (in particular Application::pop)
    # after the OPDS source premise is checked. Price the final prefix.
    pump = model.load(str(paired.WORK / "selected-production-chains"))["routes"]["opds-browser-download-progress"]
    cancel = paired.read(out / paired.WORK / "rebind-proof.json")["release download progress"]
    suffix = cancel["suffix"]
    selected = paired.names(pump)
    chain = selected[:selected.index(suffix[0])] + suffix
    bound = sum(model.frame[n] for n in chain)
    paired.require(bound <= pump["total"], "Cancellation exceeds qualified download progress")
    (folder / "download.json").write_text(json.dumps(dict(cancel, chain=chain, bound=bound), indent=2) + "\n")
    table = []
    least = {}
    for row in rows:
        paired.require(not row.diff.gaps and row.release == row.default, f"Missing physical prefix {row.key}")
        used = paired.STACK[row.task] - row.left
        spare = row.left - RESERVES[row.task]
        table.append((row.task, row.key, row.release, row.limit, row.limit - row.release,
                      used, row.left, spare, row.witness))
        least.setdefault(row.task, dict(key=row.key, used=used, left=row.left, spare=spare))
    paired.require(least.keys() == RESERVES.keys(), "Missing release task")
    paired.write_table(folder / "physical.tsv",
                       ("task", "key", "bound", "ceiling", "ceiling_spare", "used", "left", "spare", "witness"),
                       table)
    edges = model.load(str(paired.WORK / "selected-edge-audit"))
    kinds = Counter(edge["kind"] for edge in edges["edges"])
    sites = [(task, pc, op, n, " | ".join(sorted(pair.sources.get((n, pc), ()))))
             for task in paired.STACK for pc, op, n in model.sites(task)]
    paired.write_table(folder / "indirect.tsv", ("task", "pc", "op", "caller", "source"), sites)
    result = dict(elf=model.image.digest, rows=len(rows), least=least, edges=kinds,
                  ratchet_failures=summary["failures"])
    (folder / "coverage.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Release physical bounds", len(rows), least)
    check_bounds(rows, edges["unresolved"])
