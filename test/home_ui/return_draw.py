"""Count notifications after the last storage operation of a successful return."""
from pathlib import Path
import subprocess
import tempfile

from facade_oracle import HERE, extracted
from input_oracle import method


def check():
    app = 'rust/crates/xp-ffi/src/app/'
    # Use the same runtime and successful rebuild as the Library entry probe.
    source = (HERE / 'library_entry.rs').read_text().split('fn main()')[0]
    source += extracted(app + 'mod.rs', ['fn request_update()'])
    source = source.replace('// APP_METHODS', extracted(app + 'mod.rs', [
        'fn request(&self, immediate:', 'fn flush_update(&self)', 'fn request_update(&self)']))
    source = source.replace('struct State {', 'struct State { revealed: i32,')
    returned = extracted(app + 'library_list/session.rs', ['fn returned(&self,'])
    delete = method(returned, '(Some(Pending::Delete(path)),')
    rebuild = method(delete, 'if self.rebuild(s)')
    source = source.replace('// SCREEN_METHODS', '''
        fn reset(&self, _: &mut Shelf) {}
        fn deleted(&self, a: &App, s: &mut Shelf) {
            let guard = a.render_lock();
            ''' + rebuild + '''
        }
    ''')
    files = extracted(app + 'files/device.rs', ['fn returned(&self,'])
    reload = method(files, 'if let Some(reload) = reload')
    after_apply = reload.split('drop(guard);')[1].rsplit('}', 1)[0]
    source += '''
        fn reloaded(app: &App) {
        ''' + after_apply + '''
        }
        fn main() {
            let screen = Screen::default();
            screen.deleted(current(), &mut Shelf::default());
            assert_eq!(screen.popups.get(), 1);
            assert_eq!(screen.lock().with(|m| m.state.revealed), -1);
            // A pop without a pending transition asks for the parent draw.
            current().request_update();
            let library = notifications();
            reloaded(current());
            current().request_update();
            assert_eq!([library, notifications()], [1, 1], "Library delete and Files reload");
        }
    '''
    with tempfile.TemporaryDirectory() as directory:
        probe = Path(directory) / 'return-draw'
        subprocess.run(['rustc', '--edition=2021', '-Awarnings', '-', '-o', probe],
                       input=source, text=True, check=True)
        subprocess.run([probe], check=True)


if __name__ == '__main__':
    check()
