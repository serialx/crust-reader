"""Link manager entry points with the USB-enabled Rust host archive."""
from pathlib import Path
import subprocess
import tempfile
import prepare

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def check(archive, actions):
    manager = (ROOT / 'src/activities/ActivityManager.cpp').read_text()
    methods = [prepare.extract(manager, 'ActivityManager', name)
               for name in ('loop', 'popActivity', 'requiresExclusiveStorageLoop')]
    source = (HERE / 'usb_manager.cpp').read_text().replace('// PRODUCTION_METHODS', '\n'.join(methods))
    physical = (ROOT / 'src/activities/network/UsbPhysical.cpp').read_text()
    source = source.replace('// RESTART_LEAF', '\n'.join(
        prepare.helper(physical, name) for name in ('xp_usb_prepare_restart', 'xp_usb_finish_restart')))
    with tempfile.TemporaryDirectory() as directory:
        out = Path(directory)
        (out / 'manager.cpp').write_text(source)
        subprocess.run(['c++', '-std=c++20', '-DXP_APP_TEST', '-DXP_FFI_HOST_FAULT_INJECTION', '-DXP_SD_FONT_CATALOG', '-pthread',
                        '-I', ROOT / 'test/sdfont_legacy/abi', '-I', ROOT / 'test/ui_runtime',
                        '-I', ROOT / 'rust/crates/xp-ffi/include', out / 'manager.cpp',
                        ROOT / 'test/cmake/xp_ffi_host.cpp', archive, '-o', out / 'manager'], check=True)
        for stage in ('build', 'paint'):
            for action in actions:
                subprocess.run([out / 'manager', stage, action], check=True, timeout=15)
