#!/usr/bin/env python3
"""Check that rustc links C++ objects with the library their compiler uses, on each kind of host."""
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest import mock

from rust_host import cxx_command, generated_i18n_directory, rustc_cxx_link_args

# A driver that adds its own C++ library, as real ones do, unless -nodefaultlibs stops it.
# It fails like a linker with undefined symbols when that library is missing.
DRIVER = '''#!/bin/sh
library={library}
defaults=yes
named=no
for argument; do
  case "$argument" in
    -stdlib=libc++) library=c++ ;;
    -nodefaultlibs) defaults=no ;;
  esac
done
for argument; do
  [ "$argument" = "-l$library" ] && named=yes
done
printf '%s\\n' "library=$library" "$@" > "{log}"
[ $defaults = yes ] || [ $named = yes ] || {{ echo "undefined symbols of $library" >&2; exit 1; }}
'''
# Host: driver name, library without arguments, CXX_COMPILER_ARG1, library it must link.
HOSTS = {
    'macOS': ('c++', 'c++', '', 'c++'),
    'Linux GCC': ('g++', 'stdc++', '', 'stdc++'),
    'Linux clang with libc++': ('clang++', 'stdc++', '-stdlib=libc++', 'c++'),
}


class GeneratedHeaders(unittest.TestCase):
    def test_archive_layouts_and_conflicts(self):
        with TemporaryDirectory() as work:
            release = Path(work).resolve()
            archive = release / 'libxp_ffi.a'
            output = release / 'published/I18nKeys.h'
            script = Path(__file__).parent / 'cmake/generated_i18n.cmake'

            def publish():
                return subprocess.run(['cmake', f'-DARCHIVE={archive}', f'-DOUTPUT={output}', '-P', script],
                                      capture_output=True, text=True)

            with self.assertRaisesRegex(AssertionError, 'missing generated'):
                generated_i18n_directory(archive)
            self.assertNotEqual(publish().returncode, 0)
            for layout in ('xp-core-abc', 'xp-core/def'):
                header = release / 'build' / layout / 'out/I18nKeys.h'
                header.parent.mkdir(parents=True)
                header.write_bytes(b'ids')
                self.assertEqual(generated_i18n_directory(archive), header.parent)
                result = publish()
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(output.read_bytes(), b'ids')
                header.unlink()
                output.unlink()
            header.write_bytes(b'first')
            (release / 'build/xp-core-abc/out/I18nKeys.h').write_bytes(b'second')
            with self.assertRaisesRegex(AssertionError, 'conflicting generated'):
                generated_i18n_directory(archive)
            rejected = publish()
            self.assertNotEqual(rejected.returncode, 0)
            self.assertIn('conflicting generated', rejected.stderr)
            self.assertFalse(output.exists())


class RustHostLink(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.work = Path(directory.name)
        (self.work / 'main.rs').write_text('fn main() {}\n')
        self.log = self.work / 'link.log'

    def host(self, name):
        driver, library, argument, linked = HOSTS[name]
        path = self.work / driver
        path.write_text(DRIVER.format(library=library, log=self.log))
        path.chmod(0o755)
        self.log.unlink(missing_ok=True)
        return mock.patch.dict(os.environ, CXX=str(path), CXX_COMPILER_ARG1=argument), linked

    def link(self, arguments):
        return subprocess.run(['rustc', '--edition=2021', self.work / 'main.rs', *arguments,
                               '-o', self.work / 'main'], capture_output=True, text=True)

    def test_the_driver_links_its_own_library(self):
        for name in HOSTS:
            with self.subTest(name):
                environment, linked = self.host(name)
                with environment:
                    result = self.link(rustc_cxx_link_args(self.work / 'native.o'))
                self.assertEqual(result.returncode, 0, result.stderr)
                library, *arguments = self.log.read_text().splitlines()
                self.assertEqual(library, f'library={linked}')
                self.assertIn(str(self.work / 'native.o'), arguments)
                self.assertFalse({'-nodefaultlibs', '-lc++', '-lstdc++'} & set(arguments), arguments)

    def test_a_library_chosen_by_platform_fails_with_libcxx_on_linux(self):
        # The arguments used before: right with GCC, undefined std::__1 symbols on CI.
        for name, links in (('Linux GCC', True), ('Linux clang with libc++', False)):
            with self.subTest(name):
                environment, _ = self.host(name)
                with environment:
                    compiler, *fixed = cxx_command()
                    result = self.link([f'-Clinker={compiler}', '-Cdefault-linker-libraries=no',
                                        *(f'-Clink-arg={argument}' for argument in fixed),
                                        '-Clink-arg=-lstdc++'])
                self.assertEqual(result.returncode == 0, links, result.stderr)
                if not links:
                    self.assertIn('undefined symbols of c++', result.stderr)

    def test_the_default_compiler_is_cxx_from_the_path(self):
        with mock.patch.dict(os.environ):
            os.environ.pop('CXX', None)
            os.environ.pop('CXX_COMPILER_ARG1', None)
            self.assertEqual(cxx_command(), ['c++'])


if __name__ == '__main__':
    unittest.main()
