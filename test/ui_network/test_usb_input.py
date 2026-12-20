"""Render and loop on separate threads. Exercise active faults after another refusal."""
import sys
from usb_fixture import check

check(sys.argv[1], ['delayed', 'stale', 'active-io', 'active-suspend', 'active'])
