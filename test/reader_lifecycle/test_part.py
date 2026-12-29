"""CTest selects the positive part. Standalone invocations keep the complete driver."""
import os


def positive_only():
    return os.environ.get("XP_READER_TEST_PART") == "positive"


def link_build_inputs(root, copy):
    """The copied Rust workspace includes app-test sources from test/."""
    for name in ('scripts', 'lib', 'src', 'test'):
        (copy / name).symlink_to(root / name, target_is_directory=True)
