pub mod replace;
pub mod plan;
mod remote;
mod ui;

use serde::Deserialize;
use std::{fs, path::{Path, PathBuf}, sync::Mutex};

static STATE: Mutex<Option<State>> = Mutex::new(None);

struct State {
    plugin_dir: PathBuf,
    data_dir: PathBuf,
    temp_dir: PathBuf,
}

#[derive(Clone, Copy)]
#[repr(C)]
struct Context { token: u64, request: unsafe extern "C" fn(u64, u32, *const u8, usize, *mut u8, usize) -> isize }
static CONTEXT: Mutex<Option<Context>> = Mutex::new(None);

#[derive(Deserialize)]
struct Manifest {
    id: String,
    version: String,
    #[serde(default)] metadata: std::collections::BTreeMap<String, String>,
}

fn state() -> Result<std::sync::MutexGuard<'static, Option<State>>, &'static str> {
    STATE.lock().map_err(|_| "update_busy")
}

fn record(state: &State, message: &str) -> Result<(), &'static str> {
    fs::create_dir_all(&state.data_dir).map_err(|_| "update_io")?;
    let log = state.data_dir.join("update.log");
    let mut old = fs::read_to_string(&log).unwrap_or_default();
    old.push_str(message);
    old.push(char::from(10));
    fs::write(log, old).map_err(|_| "update_io")
}

fn scan(root: &Path, out: &mut Vec<serde_json::Value>) {
    let Ok(entries) = fs::read_dir(root) else { return; };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() { continue; }
        let manifest = path.join("app/plugin.yml");
        if let Ok(bytes) = fs::read(&manifest)
            && let Ok(item) = serde_yaml_ng::from_slice::<Manifest>(&bytes)
        {
            out.push(serde_json::json!({
                "id": item.id,
                "version": item.version,
                "source": item.metadata.get("distribution.source"),
                "path": path,
            }));
        }
        scan(&path, out);
    }
}

fn installed(root: &Path) -> Vec<remote::Installed> {
    let mut out = Vec::new();
    fn walk(root: &Path, out: &mut Vec<remote::Installed>) {
        let Ok(entries) = fs::read_dir(root) else { return };
        for entry in entries.flatten() {
            let path = entry.path(); if !path.is_dir() { continue; }
            let file = path.join("app/plugin.yml");
            if let Ok(bytes) = fs::read(&file) && let Ok(item) = serde_yaml_ng::from_slice::<Manifest>(&bytes) {
                out.push(remote::Installed { id: item.id, version: item.version, source: item.metadata.get("distribution.source").cloned(), path: path.clone() });
            }
            walk(&path, out);
        }
    }
    walk(root, &mut out); out
}

fn lifecycle(id: &str, op: u32) -> Result<(), &'static str> {
    let ctx = CONTEXT.lock().map_err(|_| "update_busy")?.ok_or("context_missing")?;
    let bytes = id.as_bytes();
    let rc = unsafe { (ctx.request)(ctx.token, op, bytes.as_ptr(), bytes.len(), std::ptr::null_mut(), 0) };
    if rc == 0 { Ok(()) } else { Err("lifecycle_failed") }
}

fn update_installed(s: &State, id: &str) -> Result<(), &'static str> {
    let root = std::env::current_exe().map_err(|_| "update_io")?.parent().ok_or("update_io")?.join("plugins");
    let apps = installed(&root);
    let app = apps.iter().find(|a| a.id == id).ok_or("app_missing")?.clone();
    let candidate = remote::check(std::slice::from_ref(&app)).map_err(|_| "release_query")?.into_iter().next().ok_or("no_update")?;
    let staged = remote::download_and_stage(&candidate, &s.temp_dir).map_err(|_| "package_invalid")?;
    lifecycle(id, 12)?;
    let plan = plan::UpdatePlan { root: root.clone(), temp: s.temp_dir.clone(), manager_pid: None, runtime_pid: None, restart: None, force: false, timeout_seconds: 10,
        targets: vec![plan::Target { destination: app.path.join("app"), staged, backup: s.temp_dir.join("backup").join(id) }] };
    replace::replace(&plan)?;
    lifecycle(id, 13)
}

fn install(s: &State, source: &str) -> Result<(), &'static str> {
    let root = std::env::current_exe().map_err(|_| "update_io")?.parent().ok_or("update_io")?.to_path_buf();
    let candidate = remote::available(source).map_err(|_| "release_query")?.into_iter().max_by(|a, b| semver::Version::parse(&a.version).ok().cmp(&semver::Version::parse(&b.version).ok())).ok_or("no_package")?;
    let staged_app = remote::download_and_stage(&candidate, &s.temp_dir).map_err(|_| "package_invalid")?;
    let group = root.join("plugins/External");
    fs::create_dir_all(&group).map_err(|_| "update_io")?;
    let marker = group.join("group.yml");
    if !marker.exists() { fs::write(&marker, [b'n', b'a', b'm', b'e', b':', b' ', b'E', b'x', b't', b'e', b'r', b'n', b'a', b'l', 10]).map_err(|_| "update_io")?; }
    let destination = group.join(&candidate.id);
    let plan = plan::UpdatePlan { root: root.clone(), temp: s.temp_dir.clone(), manager_pid: None, runtime_pid: None, restart: None, force: false, timeout_seconds: 10,
        targets: vec![plan::Target { destination: destination.clone(), staged: staged_app.parent().unwrap().to_path_buf(), backup: s.temp_dir.join("backup").join(&candidate.id) }] };
    replace::replace(&plan)?;
    let _ = lifecycle(&candidate.id, 13);
    record(s, &format!("installed {} {}", candidate.id, candidate.version))
}

fn uninstall(s: &State, id: &str) -> Result<(), &'static str> {
    let root = std::env::current_exe().map_err(|_| "update_io")?.parent().ok_or("update_io")?.join("plugins");
    let app = installed(&root).into_iter().find(|a| a.id == id).ok_or("app_missing")?;
    if app.id == "plughelm.update" { return Err("cannot_uninstall_self"); }
    lifecycle(id, 12)?;
    fs::remove_dir_all(app.path.join("app")).map_err(|_| "uninstall_failed")?;
    let _ = fs::remove_dir(app.path);
    record(s, &format!("uninstalled {id}"))
}

fn check_updates(s: &State) -> Result<(), &'static str> {
    let root = std::env::current_exe().map_err(|_| "update_io")?
        .parent().ok_or("update_io")?.join("plugins");
    let mut apps = Vec::new();
    scan(&root, &mut apps);
    fs::create_dir_all(&s.temp_dir).map_err(|_| "update_io")?;
    fs::write(s.temp_dir.join("installed.json"), serde_json::to_vec_pretty(&apps).unwrap())
        .map_err(|_| "update_io")?;
    record(s, &format!("checked {} installed apps", apps.len()))
}

fn apply(s: &State, force: bool, input: &str) -> Result<(), &'static str> {
    let plan_path = if input.is_empty() { s.temp_dir.join("update-plan.json") } else { PathBuf::from(input) };
    let mut plan = plan::UpdatePlan::read(&plan_path)?;
    plan.root = std::env::current_exe().map_err(|_| "update_io")?
        .parent().ok_or("update_io")?.to_path_buf();
    plan.temp = s.temp_dir.clone();
    plan.force = force;
    record(s, if force { "apply force requested" } else { "apply requested" })?;
    replace::spawn_helper(&plan, &s.plugin_dir)
}

/// # Safety
/// The host lends the input buffer only for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn plughelm_v1(op: u32, data: *const u8, len: usize) -> i32 {
    let result = std::panic::catch_unwind(|| {
        if len > 65536 || (len != 0 && data.is_null()) { return false; }
        let bytes = if len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(data, len) } };
        match op {
            4 if len == size_of::<Context>() => { *CONTEXT.lock().unwrap() = Some(unsafe { data.cast::<Context>().read_unaligned() }); true }
            1 if !bytes.is_empty() => {
                let Ok(path) = std::str::from_utf8(bytes) else { return false; };
                let data_dir = PathBuf::from(path);
                let Some(plugin_dir) = data_dir.parent().map(Path::to_path_buf) else { return false; };
                let temp_dir = plugin_dir.join("temp");
                if fs::create_dir_all(&temp_dir).is_err() { return false; }
                let Ok(mut slot) = state() else { return false; };
                *slot = Some(State { plugin_dir, data_dir, temp_dir });
                true
            }
            2 if !bytes.is_empty() => {
                let Ok(action) = std::str::from_utf8(bytes) else { return false; };
                let Ok(mut slot) = state() else { return false; };
                let Some(s) = slot.as_mut() else { return false; };
                let (name, input) = action.split_once(':').unwrap_or((action, ""));
                match name {
                    "settings" => {
                        let ok = record(s, "settings requested").is_ok();
                        if ok { ui::show(installed(&s.plugin_dir)); }
                        ok
                    }
                    "check" => check_updates(s).is_ok(),
                    "update" => update_installed(s, input).is_ok(),
                    "install" => install(s, input).is_ok(),
                    "uninstall" => uninstall(s, input).is_ok(),
                    "apply" => apply(s, false, input).is_ok(),
                    "force" => apply(s, true, input).is_ok(),
                    _ => false,
                }
            }
            3 => { ui::stop(); *CONTEXT.lock().unwrap() = None; state().is_ok_and(|mut slot| { *slot = None; true }) },
            _ => false,
        }
    });
    i32::from(!matches!(result, Ok(true)))
}
