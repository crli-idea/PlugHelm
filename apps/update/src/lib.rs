pub mod replace;
pub mod plan;
mod window;

use serde::Deserialize;
use std::{fs, path::{Path, PathBuf}, sync::Mutex};

static STATE: Mutex<Option<State>> = Mutex::new(None);

struct State {
    plugin_dir: PathBuf,
    data_dir: PathBuf,
    temp_dir: PathBuf,
}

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
                        if ok { window::show("Temporary directory: plugin/temp. Updates run through update-helper.exe."); }
                        ok
                    }
                    "check" => {
                        let ok = check_updates(s).is_ok();
                        if ok { window::show("Installed plugins scanned. Results are in data/ and temp/."); }
                        ok
                    }
                    "apply" => apply(s, false, input).is_ok(),
                    "force" => apply(s, true, input).is_ok(),
                    _ => false,
                }
            }
            3 => state().is_ok_and(|mut slot| { *slot = None; true }),
            _ => false,
        }
    });
    i32::from(!matches!(result, Ok(true)))
}
