"""Bind the existing HTTP diagnostic routes to their linked Rust implementations."""
from collections import Counter
import json
from pathlib import Path

from linked import require

OLD = ("httptransfer::(anonymous namespace)::diagnostic("
       "XpHttpDiagnostic, XpHttpBytes, XpHttpBytes, unsigned int, unsigned int)")
REPORT = "<xp_ffi::http_transfer::abi::Diagnostics>::report"
TRACE = "logPrintf(char const*, char const*, char const*, ...)"
COMMON = "xp_ffi::http_transfer::transfer::common_entry"
CATALOG = "xp_ffi::http_transfer::transfer::catalog_entry"


def rebind(routes, functions, blocks, proof, dispatch=None):
    if dispatch is None:
        dispatch = json.loads(Path(__file__).with_name("data").joinpath("dispatch.json").read_text())
    require(not any(n.startswith(OLD) for n in functions), "retired HTTP callback still linked")
    for caller in (COMMON, CATALOG):
        require(OLD not in dispatch[caller]["targets"], "retired HTTP callback still bound")

    # Keep all original route identities and trace suffixes. Rust can inline
    # the diagnostic into the catalog GET. Charge that caller directly then.
    count = Counter()
    changes = {}
    for label, row in routes.items():
        chain = row["segments"]
        if OLD not in chain:
            continue
        index = chain.index(OLD)
        caller = chain[index - 1]
        require(caller in (COMMON, CATALOG), f"unknown HTTP diagnostic caller {label}")
        traced = index + 1 < len(chain)
        require(not traced or chain[index + 1] == TRACE, f"unknown diagnostic suffix {label}")
        count[caller, traced] += 1
        path = []
        if f"<{REPORT}>" in blocks[caller]:
            path.append(REPORT)
        site = path[-1] if path else caller
        require(f"<{TRACE}>" in blocks[site], f"missing direct HTTP log edge {site}")
        changes[label] = dict(caller=caller, retired=OLD, via=path, trace=TRACE)
        chain[index:index + 1] = path
    require(count == {(COMMON, False): 8, (COMMON, True): 42,
                      (CATALOG, False): 3, (CATALOG, True): 18},
            f"HTTP diagnostic route coverage changed {count}")
    proof["HTTP diagnostic successors"] = changes
