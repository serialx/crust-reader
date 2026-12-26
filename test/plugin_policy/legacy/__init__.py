"""Host bindings for the frozen fd624d61d plugin service."""
from pathlib import Path


def host_args():
    # Select fd624d61d's dirtyServices before the live LibraryBuilder stub.
    here = Path(__file__).resolve().parent
    return [f'-I{here / "stubs"}', '-include', here / 'loans.h', here / 'host.cpp']
