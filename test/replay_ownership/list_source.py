"""app/scene/list.rs with the row types that it takes from app/presentation_source.rs."""
from pathlib import Path

APP = Path(__file__).resolve().parents[2] / "rust/crates/xp-ffi/src/app"
X3_ONLY = '    #[cfg(feature = "display-uc8253")]\n'


def list_source():
    listing = (APP / "scene/list.rs").read_text()
    types = (APP / "presentation_source.rs").read_text()
    start = listing.index("pub(in crate::app) use crate::app::presentation_source::{")
    end = listing.index("};\n", start) + 3
    types = types[types.index("pub(in crate::app) type Use"):]
    # list.rs is built for X3 only. The host checks have no board features.
    assert types.count(X3_ONLY) == 1
    return listing[:start] + types.replace(X3_ONLY, "") + listing[end:]
