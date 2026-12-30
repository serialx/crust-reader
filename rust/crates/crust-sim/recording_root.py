"""Location of the recording tools for this replay subprocess only."""
import os
from pathlib import Path

# Direct runners use their own checkout. reader_sets supplies one root to all
# partitions. Never use this path for the candidate, its sources or its tools.
ROOT = Path(os.environ.get("CRUST_SIM_RECORDING_ROOT", Path(__file__).resolve().parents[3]))
