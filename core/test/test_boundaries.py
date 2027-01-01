"""Run the real gate in a disposable repository, never mutate the working tree."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


class Architecture(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.gate = self.root / "core/test/boundaries.py"
        self.gate.parent.mkdir(parents=True)
        shutil.copyfile(Path(__file__).with_name("boundaries.py"), self.gate)
        self.write("apps/example/plugin.yml", "id: example.task\nentry: sample.dll\n")

    def write(self, name, data):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(data, encoding="utf8")

    def check(self, error=None):
        result = subprocess.run([sys.executable, "-B", self.gate], cwd=self.root,
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, int(bool(error)), result.stderr)
        if error:
            self.assertIn(error, result.stderr)

    def test_ui_calls_business(self):
        self.write("apps/example/src/ui.rs", 'fn draw() { show(state.last_update()); } // fs::read\n'
                                          'const LABEL: &str = "fs::write";')
        self.write("apps/example/src/state.rs", 'fn load() { let _ = std::fs::read("state"); }')
        self.check()

    def test_ui_reads_state(self):
        self.write("apps/example/src/ui.rs", 'fn draw() { let _ = std::fs::\nread_to_string("state"); }')
        self.check("UI direct I/O")

    def test_ui_cannot_rename_io(self):
        for source in ('use std::fs as disk; fn draw(){ let _ = disk::read("state"); }',
                       'use std::{fs::{self as disk, read as load}}; fn draw(){ let _ = load("state"); }',
                       'use std::{net::TcpStream as Wire}; fn draw(){ let _ = Wire::connect("addr"); }',
                       'use std::process::Command as Run; fn draw(){ let _ = Run::new("cmd"); }',
                       'use std::net::TcpStream as Client; fn draw(){ let _ = Client::connect("addr"); }'):
            with self.subTest(source=source):
                self.write('apps/example/src/ui.rs', source)
                self.check('UI direct I/O')
        self.write('apps/example/src/ui.rs', 'use crate::logic as disk; fn draw(){ disk::read(); }')
        self.check()

    def test_ui_download(self):
        self.write("apps/example/src/view.rs", 'fn load() { let _ = reqwest::get(url); }')
        self.check("UI direct I/O")

    def test_sdk_must_not_own_lifecycle(self):
        self.write("libs/sdk/src/lib.rs", "pub trait Module { fn start() -> Self; fn stop(self); }")
        self.check("SDK lifecycle")

    def test_sdk_request_is_not_lifecycle(self):
        self.write("libs/sdk/src/lib.rs", "pub const START_INSTANCE: u8 = 13; // fn stop()\n"
                                         "impl Session { pub fn request(self, op: u8) {} }")
        self.check()

    def test_app_helpers_must_not_share_instances(self):
        self.write('libs/app/src/lib.rs', 'static LIVE: Mutex<Option<Session>> = Mutex::new(None);')
        self.check('shared instance')
        self.write('libs/app/src/lib.rs', 'pub struct Instance<T>(Mutex<Option<T>>);')
        self.check()

    def test_app_helpers_cannot_depend_on_ui(self):
        self.write('libs/app/Cargo.toml', '[dependencies]\nwidgets={path="../ui"}')
        self.write('libs/ui/Cargo.toml', '[package]\nname="dialog-layout"')
        self.check('Forbidden dependency')
        self.write('libs/app/Cargo.toml', '[dependencies]\nclient={path="../sdk"}')
        self.write('libs/sdk/Cargo.toml', '[package]\nname="plughelm-sdk"')
        self.check()

    def test_business_cannot_obtain_session_from_ui(self):
        self.write("apps/example/src/lib.rs", "impl State { fn new() -> Self { Self { host: native::\nsession() } } }")
        self.check("session from UI")

    def test_window_library_cannot_store_runtime_context(self):
        self.write("libs/ui/native/dialog.rs", "static BINDING: Mutex<Option<Context>> = Mutex::new(None);")
        self.check("UI library owns Runtime binding")

    def test_window_library_can_store_layout_and_apply_dpi(self):
        self.write("libs/ui/native/dialog.rs", "struct Dialog { dpi: Option<i32> }\n"
                                              "impl Dialog { fn set_default(&mut self, dpi: Option<i32>) { self.dpi = dpi; } }")
        self.check()

    def test_business_cannot_import_view(self):
        self.write("apps/example/src/service.rs", "use crate::view::Window as Panel;")
        self.check("business depends on UI")

    def test_business_cannot_alias_ui(self):
        self.write("apps/example/src/service.rs", "use crate::ui as screen; fn run() { screen::show(); }")
        self.check("business depends on UI")

    def test_business_cannot_hide_view_import_with_hwnd(self):
        self.write("apps/example/src/service.rs", "use crate::view::Panel; fn run(h: HWND) { Panel::show(h); }")
        self.check("business depends on UI")

    def test_business_can_name_local_window_variable(self):
        self.write("apps/example/src/service.rs", "fn stats(window: usize) -> usize { window + 1 }")
        self.check()

    def test_entry_injects_session_and_opens_ui(self):
        self.write("apps/example/src/lib.rs", "fn start(host: Session) { ui::show(State::new(host)); }")
        self.write("apps/example/src/state.rs", 'impl State { fn new(host: Session) -> Self { Self { host } } }')
        self.check()

    def test_core_with_renamed_dependency(self):
        self.write("core/Cargo.toml", '[target.x86_64-pc-windows-msvc.dependencies]\n'
                   'client = { package = "reqwest", version = "0.12" }')
        self.check("network/UI crate reqwest")

    def test_core_requires_optional_library(self):
        self.write("core/Cargo.toml", '[build-dependencies]\nkit = { path = "../libs/kit" }')
        self.check("outside core/")

    def test_only_public_contract_can_be_shared(self):
        self.write('core/contract/Cargo.toml','[package]'+chr(10)+'name="plughelm-tree"')
        self.write('apps/example/Cargo.toml','[dependencies]'+chr(10)+'plughelm-tree={path="../../core/contract"}')
        self.check()
        self.write('core/Cargo.toml','[package]'+chr(10)+'name="plughelm-core"')
        self.write('apps/example/Cargo.toml','[dependencies]'+chr(10)+'plughelm-core={path="../../core"}')
        self.check('Forbidden dependency')

    def test_indirect_ui_dependency(self):
        self.write("apps/example/logic/Cargo.toml", '[dependencies]\nbridge={path="../../../libs/bridge"}')
        self.write("libs/bridge/Cargo.toml", '[dependencies]\nlayout={path="../ui"}')
        self.write("libs/ui/Cargo.toml", '[package]\nname="dialog-layout"')
        self.check("logic -> libs/bridge -> libs/ui")

    def test_source_escape(self):
        self.write("apps/example/src/panel.rs", "pub fn draw() {}")
        self.write("apps/example/logic/lib.rs", '#[path="../src/panel.rs"] mod renamed;')
        self.check("logic source outside package")

    def test_compiler_follows_macro_include(self):
        from compiled import host, verify
        self.write('apps/example/Cargo.toml','[workspace]\nmembers=["logic"]\nresolver="3"')
        self.write('apps/example/logic/Cargo.toml','[package]\nname="fixture"\nversion="0.1.0"\nedition="2024"\n[lib]\npath="lib.rs"')
        app = self.root / 'apps/example'
        subprocess.run(['cargo','generate-lockfile','--offline'], cwd=app, check=True)
        self.write('apps/example/src/panel.rs','pub fn draw() {}')
        self.write('apps/example/logic/lib.rs','include!(concat!("../src/", "panel.rs"));')
        with self.assertRaisesRegex(ValueError, 'outside source'):
            verify(app,host())
        self.write('apps/example/logic/lib.rs','mod local; pub use local::read;')
        self.write('apps/example/logic/local.rs','pub fn read() {}')
        verify(app,host())

    def test_logic_cannot_import_ui_by_alias(self):
        self.write("apps/example/logic/worker.rs", "use crate::{ui as panel}; fn run() {panel::draw();}")
        self.check("business depends on UI")

    def test_compiler_checks_helper_and_library_boundaries(self):
        from compiled import host, verify
        app = self.root / 'apps/example'
        self.write('apps/example/Cargo.toml', '[workspace]\nmembers=["logic"]\n[package]\nname="entry"\nversion="0.1.0"\nedition="2024"')
        self.write('apps/example/logic/Cargo.toml', '[package]\nname="actions"\nversion="0.1.0"\nedition="2024"\n[lib]\npath="lib.rs"')
        self.write('apps/example/logic/lib.rs', 'pub fn read() {}')
        self.write('apps/example/src/lib.rs', 'pub fn entry() {}')
        self.write('apps/other/worker.rs', 'fn main() {}')
        self.write('apps/example/src/bin/tool.rs', 'include!(concat!("../../../", "other/worker.rs"));')
        subprocess.run(['cargo', 'generate-lockfile', '--offline'], cwd=app, check=True)
        with self.assertRaisesRegex(ValueError, 'outside source'):
            verify(app, host())
        self.write('apps/example/src/bin/tool.rs', 'fn main() {}')
        verify(app, host())

    def test_logic_can_use_optional_sdk(self):
        self.write("apps/example/logic/Cargo.toml", '[dependencies]\nclient={path="../../../libs/sdk"}')
        self.write("libs/sdk/Cargo.toml", '[package]\nname="plughelm-sdk"')
        self.check()

    def test_semantic_alias_through_reexport(self):
        app = self.root / 'apps/example'
        self.write('apps/example/Cargo.toml', '[package]\nname="aliases"\nversion="0.1.0"\nedition="2024"')
        self.write('apps/example/src/lib.rs', 'mod window; pub use window::draw as repaint; mod worker;')
        self.write('apps/example/src/window.rs', '/// Draw the current view.\n#[inline]\npub fn draw() {}')
        self.write('apps/example/src/worker.rs', 'pub fn work() { crate::repaint(); }\nfn draw() {}')
        from functions import connect, inventory
        from modules import index, verify
        subprocess.run(['cargo', 'generate-lockfile', '--offline'], cwd=app, check=True)
        rows, texts = inventory([app], self.root)
        connect(rows, texts, index(app), self.root)
        view, worker, other = rows
        self.assertEqual(view['doc'], 'Draw the current view.')
        self.assertEqual(worker['doc'], '')
        self.assertEqual(worker['targets'], {0})
        self.assertEqual(view['callers'], {1})
        self.assertFalse(other['callers'])
        with self.assertRaisesRegex(ValueError, 'business depends on UI'):
            verify(app)
        self.write('apps/example/src/lib.rs', 'mod window; mod worker;')
        self.write('apps/example/src/window.rs', 'pub fn draw() { crate::worker::work(); }')
        self.write('apps/example/src/worker.rs', 'pub fn work() {}')
        verify(app)


    def test_sibling_by_renamed_path(self):
        self.write("apps/example/Cargo.toml", '[dependencies]\nbridge={path="../peer/logic"}')
        self.write("apps/peer/logic/Cargo.toml", '[package]\nname="anything"')
        self.check("apps/example -> apps/peer/logic")

    def test_review_compares_apps_and_counts_shared_libraries(self):
        review = self.gate.with_name('review.py')
        shutil.copyfile(Path(__file__).with_name('review.py'), review)
        self.write('apps/other/plugin.yml', 'id: other.task\nentry: second.dll')
        for app in ['example', 'other']:
            self.write(f'apps/{app}/lib.rs', 'fn run() {\n' + '    work();\n' * 6 + '}\n')
        def run(*args):
            return subprocess.run([sys.executable, '-B', review, *args], cwd=self.root,
                                  capture_output=True, text=True)
        apps = ('apps/example', 'apps/other')
        self.assertIn('same body as', run(*apps).stdout)
        self.write('apps/other/lib.rs', 'fn run() {\n' + '    other();\n' * 6 + '}\n')
        self.assertEqual(run(*apps).returncode, 0)
        self.write('libs/shared/lib.rs', 'const _: () = ();\n' * 1984)
        self.assertEqual(run('--budget').returncode, 0)
        self.write('libs/shared/lib.rs', 'const _: () = ();\n' * 1985)
        result = run('--budget')
        self.assertEqual(result.returncode, 1)
        self.assertIn('2001/2000', result.stdout)

    def test_review_finds_shared_blocks_after_renaming(self):
        review = self.gate.with_name('review.py')
        shutil.copyfile(Path(__file__).with_name('review.py'), review)
        self.write('apps/other/plugin.yml', 'id: other.task\nentry: second.dll')
        code = '''fn run(input: &[u8]) {
    let value = parse(input).unwrap();
    if !valid(&value) { return; }
    render(&value);
    finish(value);
}'''
        self.write('apps/example/lib.rs', code)
        other = code.replace('input', 'bytes').replace('value', 'item').replace('finish', 'store')
        def check(source):
            self.write('apps/other/lib.rs', source)
            return subprocess.run([sys.executable, '-B', review, 'apps/example', 'apps/other'],
                                  cwd=self.root, capture_output=True, text=True)
        result = check(other)
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn('shared block', result.stdout)
        self.assertEqual(check(other.replace('parse', 'collect').replace('valid', 'ready')).returncode, 0)

    def test_core_knows_app(self):
        self.write("core/manager/main.rs", 'fn main() { println!("example.task"); }')
        self.check("example.task")

    def test_app_knows_sibling_binary(self):
        self.write("apps/other/src/lib.rs", 'const PROVIDER: &str = "sample.dll";')
        self.check("sample.dll")


if __name__ == "__main__":
    unittest.main(verbosity=2)
