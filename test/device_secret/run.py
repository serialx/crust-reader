"""J5H first-use policy, retry and reader scope. No data in the transcript."""
from pathlib import Path
import shutil
import subprocess as sp
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
PARENT = '8c2ae0b7e06b8a1c0bc2406ade9ff0c350ad024e'
CASES = 'PMOESBWCLGXK'
MUTANTS = [
    ('1 => {', '1 | 2 => {', 'E'),
    (' && (s.commit)(s.ctx)', '', 'M'),
    ('if !state.loaded {', 'if !state.loaded { state.loaded = true;', 'C'),
    ('(self.0.close)(self.0.ctx)', '()', 'S'),
]


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError('probe hook changed')
    return source.replace(before, after)


def probe(work, frozen, fault=None):
    def source(path):
        if frozen:
            return sp.check_output(['git', 'show', f'{PARENT}:{path}'], cwd=ROOT, text=True)
        return (ROOT / path).read_text()

    for path in ['lib/DeviceSecret/DeviceSecret.h', 'rust/crates/xp-ffi/include/xp_hal.h']:
        (work / Path(path).name).write_text(source(path))
    (work / 'Logging.h').write_text(
        'extern "C" void diagnostic(const char*, const char*);\n#define LOG_ERR diagnostic\n')
    (work / 'esp_random.h').write_text('#include <nvs.h>\n')
    native = once(source('lib/DeviceSecret/DeviceSecret.cpp'), 'std::mutex', 'ObservedMutex')
    ffi = 'rust/crates/xp-ffi/src/'
    policy = source(ffi + 'hal/secret.rs')
    if fault:
        policy = once(policy, *fault[:2])
    if 'crate::settings::' in policy:
        leaves = source(ffi + 'settings.rs')
        declarations = [line for line in leaves.splitlines() if 'safe fn xp_secret_' in line]
        if len(declarations) != 9:
            raise ValueError('device storage boundary changed')
        (work / 'settings.rs').write_text('unsafe extern "C" {\n' + '\n'.join(declarations) + '\n}')
    else:
        (work / 'settings.rs').write_text('')
    (work / 'secret.rs').write_text(policy)
    scope = source(ffi + 'app/epub/book_owner/protection.rs')
    scope = (scope[scope.index('#[repr(u8)]\nenum KeyOperation'):scope.index('struct Caches')]
             + scope[scope.index('struct Key('):scope.index('impl Protection {')])
    scope = once(scope, 'unsafe { ptr::write_volatile(byte, 0) };\n        }',
                 'unsafe { ptr::write_volatile(byte, 0) };\n'
                 '        } assert!(self.0 == [0; 32]); record(b\'T\');')
    if 'BorrowSecret' in scope:
        native += """
extern "C" void borrow(void* out) {
  struct Borrow { XpHalSecret* state; XpHalSecretServices services; };
  auto* b = static_cast<Borrow*>(out);
  static uint32_t handle;
  b->state = borrowDeviceSecret(&handle, &b->services);
}
extern "C" void release() { releaseDeviceSecret(); }
"""
        scope += """
unsafe fn legacy(op: u8, out: *mut c_void) {
    extern "C" {fn borrow(out: *mut c_void); fn release();}
    match op {2 => borrow(out), 3 => release(), _ => unreachable!()}
}
"""
    else:
        scope += 'unsafe fn legacy(_: u8, _: *mut c_void) { unreachable!() }'
    (work / 'scope.rs').write_text(scope)
    (work / 'native.cpp').write_text(native)
    (work / "policy.rs").write_text("mod secret; mod settings;")
    shutil.copy(HERE / 'reader.rs', work)
    sp.run(['rustc', '--edition=2021', '-O', '--crate-type=staticlib', 'reader.rs'],
           cwd=work, check=True)
    sp.run(['c++', '-std=c++17', '-O2', '-I.', '-I', HERE, 'native.cpp', HERE / 'Probe.cpp',
            'libreader.a', '-o', 'probe'], cwd=work, check=True)
    for case in fault[2] if fault else CASES:
        status = sp.run([work / 'probe', case], capture_output=True)
        if status.returncode != int(bool(fault)) or status.stdout or status.stderr:
            raise RuntimeError(f'unexpected result at operation {case}')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as scratch:
        directory = Path(scratch)
        probe(directory, True)
        for mutant in MUTANTS:
            probe(directory, True, mutant)
        probe(directory, False)
        print('12 storage and reader cases matched. All four faults rejected.')
