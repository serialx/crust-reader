"""
PlatformIO pre-build script: inject git branch and short SHA into
CROSSPOINT_VERSION for development environments.

Results in a version string like:  1.1.0-dev-feat-kosync-xpath-05c6cf8
Use the same version in the ESP app descriptor, including for release builds.
"""

import configparser
import os
import subprocess
import sys


def warn(msg):
    print(f'WARNING [git_branch.py]: {msg}', file=sys.stderr)


def run_git_value(project_dir, args, label):
    try:
        value = subprocess.check_output(
            ['git', *args],
            text=True, stderr=subprocess.PIPE, cwd=project_dir
        ).strip()
        # Strip characters that would break a C string literal
        return ''.join(c for c in value if c not in '"\\')
    except FileNotFoundError:
        warn(f'git not found on PATH; {label} suffix will be "unknown"')
        return 'unknown'
    except subprocess.CalledProcessError as e:
        warn(
            f'git command failed (exit {e.returncode}): '
            f'{e.stderr.strip()}; {label} suffix will be "unknown"'
        )
        return 'unknown'
    except OSError as e:
        warn(
            f'OS error reading git {label}: {e}; '
            f'{label} suffix will be "unknown"'
        )
        return 'unknown'
    except Exception as e:  # pylint: disable=broad-exception-caught
        warn(
            f'Unexpected error reading git {label}: {e}; '
            f'{label} suffix will be "unknown"'
        )
        return 'unknown'


def get_git_branch(project_dir):
    branch = run_git_value(
        project_dir, ['rev-parse', '--abbrev-ref', 'HEAD'], 'branch'
    )
    # Detached HEAD has no branch name.
    if branch == 'HEAD':
        return 'detached'
    return branch


def get_git_short_sha(project_dir):
    return run_git_value(
        project_dir, ['rev-parse', '--short', 'HEAD'], 'short SHA'
    )


def get_base_version(project_dir):
    ini_path = os.path.join(project_dir, 'platformio.ini')
    if not os.path.isfile(ini_path):
        warn(f'platformio.ini not found at {ini_path}; base version will be "0.0.0"')
        return '0.0.0'
    config = configparser.ConfigParser()
    config.read(ini_path, encoding='utf-8')
    if not config.has_option('crosspoint', 'version'):
        warn('No [crosspoint] version in platformio.ini; base version will be "0.0.0"')
        return '0.0.0'
    return config.get('crosspoint', 'version')


def stamp_descriptor(env, version, check=False):
    # The Arduino core caches esp_app_desc from the first SDK build. Update
    # the linked ELF before elf2image computes the image checksum and hashes.
    def stamp(source, target, env):
        from elftools.elf.elffile import ELFFile

        with open(target[0].get_abspath(), 'r+b') as stream:
            elf = ELFFile(stream)
            symbol, = elf.get_section_by_name('.symtab').get_symbol_by_name('esp_app_desc')
            section = elf.get_section(symbol['st_shndx'])
            offset = section['sh_offset'] + symbol['st_value'] - section['sh_addr']
            stream.seek(offset)
            if symbol['st_size'] != 256 or stream.read(4) != bytes.fromhex('3254cdab'):
                raise RuntimeError('Unexpected ESP app descriptor')
            # ESP-IDF esp_app_desc_t.version is char[32] at offset 16.
            stream.seek(offset + 16)
            stream.write(version.encode()[:31].ljust(32, b'\0'))

            if check:
                # The cached core also supplies project_name[32], time[16]
                # and date[16] from whichever checkout built it first.
                stream.write(b'crust-check'.ljust(32, b'\0'))
                stream.write(b'00:00:00'.ljust(16, b'\0'))
                stream.write(b'Jan  1 1970'.ljust(16, b'\0'))

    env.AddPostAction('$BUILD_DIR/${PROGNAME}.elf', stamp)


def inject_version(env):
    # Only applies to development environments; release envs set the
    # version via build_flags in platformio.ini and are unaffected.
    if env['PIOENV'] not in (
        'default', 'device_control', 'sticky', 'ws397', 'x4pro', 'x4c', 'metalio_eink4', 'papermono', 'eego_a4',
        'picco', 'onepage'
    ):
        for flag in env.GetProjectOption('build_flags', []):
            if flag.startswith('-DCROSSPOINT_VERSION='):
                stamp_descriptor(env, flag.split('=', 1)[1].strip('\\"'))
                break
        return

    project_dir = env['PROJECT_DIR']
    base_version = get_base_version(project_dir)
    check = env['PIOENV'] == 'default' and os.environ.get('CRUST_CHECK_BUILD') == '1'
    if check:
        version_string = f'{base_version}-dev-check'
        # Use UTC epoch for __DATE__ and __TIME__, and relative DWARF paths.
        env['ENV']['SOURCE_DATE_EPOCH'] = '0'
        # GCC may record the shell's logical path (e.g. /tmp on macOS)
        # while PlatformIO supplies the physical checkout path.
        env.Append(CCFLAGS=['-fcanon-prefix-map', f'-ffile-prefix-map={project_dir}=.'])
    else:
        branch = get_git_branch(project_dir)
        short_sha = get_git_short_sha(project_dir)
        version_string = f'{base_version}-dev-{branch}-{short_sha}'

    def add_version(build_env, node):
        # Only these translation units depend on Git metadata. Keep library and
        # reader objects reusable when the branch or commit changes.
        if b'CROSSPOINT_VERSION' not in node.srcnode().get_contents():
            return node
        version_env = build_env.Clone()
        version_env.Append(CPPDEFINES=[('CROSSPOINT_VERSION', f'\\"{version_string}\\"')])
        return version_env.Object(node)

    env.AddBuildMiddleware(add_version)
    stamp_descriptor(env, version_string, check)
    print(f'CrossPoint build version: {version_string}')


# PlatformIO/SCons entry point — Import and env are SCons builtins injected at runtime.
# When run directly with Python (e.g. for validation), a lightweight fake env is used
# so the git/version logic can be exercised without a full build.
try:
    Import('env')           # noqa: F821  # type: ignore[name-defined]
    inject_version(env)     # noqa: F821  # type: ignore[name-defined]
except NameError:
    class _Env(dict):
        def Append(self, **_):
            pass

        def AddPostAction(self, *_):
            pass

        def AddBuildMiddleware(self, _):
            # Validation mode only reports the computed version.
            return None

    _project_dir = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    inject_version(_Env({'PIOENV': 'default', 'PROJECT_DIR': _project_dir, 'ENV': {}}))
