"""Link C++ and Rust in standalone regression harnesses, in either direction."""
import os
from pathlib import Path
import shlex
import subprocess

ROOT = Path(__file__).resolve().parents[1]


def cxx_command():
    """The host C++ compiler with its fixed arguments, as an argument list."""
    return [os.environ.get('CXX', 'c++'), *shlex.split(os.environ.get('CXX_COMPILER_ARG1', ''))]


def rustc_cxx_link_args(*objects):
    """rustc arguments that link C++ objects built with cxx_command() into a Rust binary.

    Only the C++ driver knows whether its objects need libc++ or libstdc++, so it does
    the link. rustc passes -nodefaultlibs unless told otherwise, which would drop that
    library. Never name the library here: CI uses clang with libc++ on Linux.
    """
    compiler, *arguments = cxx_command()
    return [f'-Clinker={compiler}', '-Cdefault-linker-libraries=yes',
            *(f'-Clink-arg={argument}' for argument in (*arguments, *objects))]


def rust_archive(*, catalog=True):
    """Use the shipping host archive, or an explicit historical catalog-off variant."""
    archive = os.environ.get('XP_TEST_RUST_ARCHIVE' if catalog else 'XP_TEST_CATALOG_OFF_ARCHIVE')
    if not archive:
        target = ROOT / ('build/rust-host' if catalog else 'build/rust-host-catalog-off')
        features = 'app-test,sd-font-catalog' if catalog else 'app-test'
        subprocess.run(['cargo', 'build', '--manifest-path', str(ROOT / 'rust/Cargo.toml'),
                        '--target-dir', str(target), '-p', 'xp-ffi', '--features', features,
                        '--release', '--locked'], check=True)
        archive = str(target / 'release/libxp_ffi.a')
    return archive


def rust_link_flags(archive=None, *, catalog=True):
    archive = rust_archive(catalog=catalog) if archive is None else archive
    # Match the selected archive's native fixture ABI.
    return ['-DXP_APP_TEST', *(['-DXP_SD_FONT_CATALOG'] if catalog else []), '-I', str(ROOT / 'test/sdfont_legacy/abi'), '-I', str(ROOT / 'test/font_cache/legacy'),
            '-I', str(ROOT / 'rust/crates/xp-ffi/include'),
            '-I', str(ROOT / 'test/reader_lifecycle'),
            str(ROOT / 'test/cmake/xp_ffi_host.cpp'), archive]


def generated_i18n_headers(release):
    """Cargo stores build output under either xp-core-HASH or xp-core/HASH."""
    build = release / 'build'
    return sorted([*build.glob('xp-core-*/out/I18nKeys.h'), *build.glob('xp-core/*/out/I18nKeys.h')])


def generated_i18n_directory(archive):
    """Directory holding the I18nKeys.h the given archive was generated with.

    Numeric StrId values only match the archive when C++ code includes this
    header instead of a separately generated one (P16-O5a-HF1).
    """
    headers = generated_i18n_headers(Path(archive).resolve().parent)
    assert headers, ('missing generated I18nKeys.h for archive', str(archive))
    contents = {path.read_bytes() for path in headers}
    assert len(contents) == 1, ('conflicting generated I18nKeys.h files', [str(path) for path in headers])
    return headers[0].parent
