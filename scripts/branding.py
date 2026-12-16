"""Read the firmware display labels for generated assets."""

import re
from pathlib import Path

_header = Path(__file__).resolve().parents[1] / "lib/Branding/Branding.h"
_labels = dict(re.findall(r'^#define CRUST_(\w+) "([^"]+)"$', _header.read_text(), re.MULTILINE))
PRODUCT_NAME = _labels["PRODUCT_NAME"]
REPOSITORY_URL = _labels["REPOSITORY_URL"]
