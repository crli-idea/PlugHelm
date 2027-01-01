use libloading::Library;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, BufWriter, Write},
    path::{Component, Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const ABI: u32 = 1;
const PROTOCOL: u32 = 1;
const START: u32 = 1;
const CALL: u32 = 2;
const STOP: u32 = 3;
const LIMIT: usize = 65_536;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

type LibraryEntry = unsafe extern "C" fn(
    u32,
    *const u8,
    usize,
    *mut u8,
    usize,
    *mut usize,
) -> i32;

#[derive(Clone, Debug, Deserialize)]
struct UiManifest {
    kind: String,
    open: String,
    #[serde(default)]
    close: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct Manifest {
    id: String,
    name: String,
    version: String,
    kind: String,
    platform: String,
    arch: String,
    entry: String,
    #[serde(default)]
    abi: Option<u32>,
    #[serde(default)]
    protocol: Option<u32>,
    actions: BTreeMap<String, String>,
    #[serde(default)]
    ui: Option<UiManifest>,
}

#[derive(Debug, Serialize)]
struct PluginView {
    id: String,
    name: String,
    version: String,
    kind: String,
    platform: String,
    arch: String,
    status: String,
    actions: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ui: Option<UiManifestView>,
}

#[derive(Debug, Serialize)]
struct UiManifestView {
    kind: String,
    open: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    close: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

struct Plugin {
    manifest: Manifest,
    folder: PathBuf,
    data: PathBuf,
    entry: PathBuf,
    status: String,
    executor: Option<Executor>,
}

enum Executor {
    Library { _library: Library, entry: LibraryEntry },
    Process(ProcessExecutor),
}

struct ProcessExecutor {
    child: Child,
    input: BufWriter<ChildStdin>,
    replies: mpsc::Receiver<String>,
    next_id: u64,
}

struct App {
    plugins: BTreeMap<String, Plugin>,
    logger: Arc<Mutex<Logger>>,
}

struct Logger {
    file: File,
}

#[derive(Debug, Deserialize)]
struct ControlRequest {
    id: u64,
    op: String,
    #[serde(default)]
    plugin: Option<String>,
    #[serde(default)]
    action: Option<String>,
}

#[derive(Debug, Serialize)]
struct ControlResponse {
    id: u64,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl Logger {
    fn open(root: &Path) -> io::Result<Self> {
        let directory = root.join("data").join("logs");
        fs::create_dir_all(&directory)?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(directory.join("plughelm.log"))?;
        Ok(Self { file })
    }

    fn write(&mut self, event: &str, detail: &str) {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.as_secs())
            .unwrap_or_default();
        let _ = writeln!(
            self.file,
            "ts={timestamp} component=core event={event} detail={detail}"
        );
        let _ = self.file.flush();
    }
}

fn log(logger: &Arc<Mutex<Logger>>, event: &str, detail: impl AsRef<str>) {
    if let Ok(mut logger) = logger.lock() {
        logger.write(event, detail.as_ref());
    }
}

impl App {
    fn load(root: &Path) -> io::Result<Self> {
        let logger = Arc::new(Mutex::new(Logger::open(root)?));
        log(&logger, "startup", format!("root={}", root.display()));
        let plugins = discover(root, &logger)?;
        Ok(Self { plugins, logger })
    }

    fn views(&self) -> Vec<PluginView> {
        self.plugins
            .values()
            .map(|plugin| PluginView {
                id: plugin.manifest.id.clone(),
                name: plugin.manifest.name.clone(),
                version: plugin.manifest.version.clone(),
                kind: plugin.manifest.kind.clone(),
                platform: plugin.manifest.platform.clone(),
                arch: plugin.manifest.arch.clone(),
                status: plugin.status.clone(),
                actions: plugin.manifest.actions.clone(),
                ui: plugin.manifest.ui.as_ref().map(|ui| UiManifestView {
                    kind: ui.kind.clone(),
                    open: ui.open.clone(),
                    close: ui.close.clone(),
                    url: ui.url.clone(),
                }),
            })
            .collect()
    }

    fn start(&mut self, id: &str) -> Result<(), String> {
        let plugin = self.plugins.get_mut(id).ok_or_else(|| "missing".to_string())?;
        if plugin.status == "unsupported" || plugin.status == "invalid" {
            return Err(plugin.status.clone());
        }
        if plugin.executor.is_some() {
            return Ok(());
        }
        fs::create_dir_all(&plugin.data).map_err(|_| "data_error".to_string())?;
        plugin.status = "starting".into();
        log(
            &self.logger,
            "plugin_start_begin",
            format!("id={id} kind={}", plugin.manifest.kind),
        );
        let result = match plugin.manifest.kind.as_str() {
            "library" => start_library(plugin),
            "process" => start_process(plugin),
            _ => Err("invalid_kind".into()),
        };
        match result {
            Ok(executor) => {
                plugin.executor = Some(executor);
                plugin.status = "ready".into();
                log(&self.logger, "plugin_start_ok", format!("id={id}"));
                Ok(())
            }
            Err(error) => {
                plugin.status = "failed".into();
                log(
                    &self.logger,
                    "plugin_start_failed",
                    format!("id={id} error={error}"),
                );
                Err(error)
            }
        }
    }

    fn call(&mut self, id: &str, action: &str) -> Result<String, String> {
        let plugin = self.plugins.get_mut(id).ok_or_else(|| "missing".to_string())?;
        if !plugin.manifest.actions.contains_key(action) {
            return Err("invalid_action".into());
        }
        let result = match plugin.executor.as_mut() {
            Some(Executor::Library { entry, .. }) => library_call(*entry, action),
            Some(Executor::Process(process)) => process.call(action),
            None => Err("stopped".into()),
        };
        if let Err(error) = &result {
            log(
                &self.logger,
                "plugin_call_failed",
                format!("id={id} action={action} error={error}"),
            );
        }
        result
    }

    fn stop(&mut self, id: &str) -> Result<(), String> {
        let plugin = self.plugins.get_mut(id).ok_or_else(|| "missing".to_string())?;
        let Some(mut executor) = plugin.executor.take() else {
            plugin.status = "stopped".into();
            return Ok(());
        };
        plugin.status = "stopping".into();
        let result = match &mut executor {
            Executor::Library { entry, .. } => library_stop(*entry),
            Executor::Process(process) => process.stop(),
        };
        drop(executor);
        match result {
            Ok(()) => {
                plugin.status = "stopped".into();
                log(&self.logger, "plugin_stop_ok", format!("id={id}"));
                Ok(())
            }
            Err(error) => {
                plugin.status = "cleanup_failed".into();
                log(
                    &self.logger,
                    "plugin_stop_failed",
                    format!("id={id} error={error}"),
                );
                Err(error)
            }
        }
    }
}

fn start_library(plugin: &Plugin) -> Result<Executor, String> {
    let library = unsafe { Library::new(&plugin.entry) }.map_err(|_| "load_failed".to_string())?;
    let entry: LibraryEntry = unsafe {
        *library
            .get::<LibraryEntry>(b"plughelm_v1\0")
            .map_err(|_| "invalid_abi".to_string())?
    };
    let payload = format!("{}\0{}", plugin.data.display(), plugin.folder.display());
    invoke_library(entry, START, payload.as_bytes()).map_err(|_| "start_failed".to_string())?;
    Ok(Executor::Library { _library: library, entry })
}

fn start_process(plugin: &Plugin) -> Result<Executor, String> {
    let debug = OpenOptions::new()
        .create(true)
        .append(true)
        .open(plugin.data.join("debug.log"))
        .map_err(|_| "debug_log".to_string())?;
    let mut child = Command::new(&plugin.entry)
        .current_dir(&plugin.folder)
        .env("PLUGHELM_DATA_DIR", &plugin.data)
        .env("PLUGHELM_PROGRAM_DIR", &plugin.folder)
        .env("PLUGHELM_PROTOCOL", PROTOCOL.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(debug))
        .spawn()
        .map_err(|_| "spawn_failed".to_string())?;
    let stdin = child.stdin.take().ok_or_else(|| "spawn_failed".to_string())?;
    let stdout = child.stdout.take().ok_or_else(|| "spawn_failed".to_string())?;
    let (send, replies) = mpsc::channel();
    thread::spawn(move || read_process_replies(stdout, send));
    let mut process = ProcessExecutor {
        child,
        input: BufWriter::new(stdin),
        replies,
        next_id: 1,
    };
    if let Err(error) = process.request("start", json!({
        "data": plugin.data,
        "program": plugin.folder,
        "protocol": PROTOCOL,
    })) {
        let _ = process.child.kill();
        let _ = process.child.wait();
        return Err(error);
    }
    Ok(Executor::Process(process))
}

fn read_process_replies(stdout: ChildStdout, send: mpsc::Sender<String>) {
    for line in BufReader::new(stdout).lines() {
        let Ok(line) = line else { break };
        if send.send(line).is_err() {
            break;
        }
    }
}

fn library_call(entry: LibraryEntry, action: &str) -> Result<String, String> {
    invoke_library(entry, CALL, action.as_bytes()).map_err(|_| "plugin_failed".into())
}

fn library_stop(entry: LibraryEntry) -> Result<(), String> {
    invoke_library(entry, STOP, &[])
        .map(|_| ())
        .map_err(|_| "cleanup_failed".into())
}

fn invoke_library(entry: LibraryEntry, operation: u32, input: &[u8]) -> Result<String, i32> {
    let mut output = vec![0; LIMIT];
    let mut written = 0usize;
    let result = unsafe {
        entry(
            operation,
            input.as_ptr(),
            input.len(),
            output.as_mut_ptr(),
            output.len(),
            &mut written,
        )
    };
    if result != 0 || written > output.len() {
        return Err(result);
    }
    output.truncate(written);
    String::from_utf8(output).map_err(|_| -1)
}

impl ProcessExecutor {
    fn request(&mut self, op: &str, payload: Value) -> Result<String, String> {
        let id = self.next_id;
        self.next_id += 1;
        let request = json!({"id": id, "op": op, "payload": payload});
        serde_json::to_writer(&mut self.input, &request).map_err(|_| "write_failed".to_string())?;
        self.input
            .write_all(b"\n")
            .and_then(|_| self.input.flush())
            .map_err(|_| "write_failed".to_string())?;
        let line = self
            .replies
            .recv_timeout(REQUEST_TIMEOUT)
            .map_err(|_| "timeout".to_string())?;
        let response: Value = serde_json::from_str(&line).map_err(|_| "protocol_error".to_string())?;
        if response.get("id").and_then(Value::as_u64) != Some(id) {
            return Err("protocol_error".into());
        }
        if response.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(response
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("plugin_failed")
                .to_string());
        }
        Ok(response
            .get("result")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }

    fn call(&mut self, action: &str) -> Result<String, String> {
        self.request("call", json!({"action": action}))
    }

    fn stop(&mut self) -> Result<(), String> {
        let result = self.request("stop", json!({})).map(|_| ());
        if result.is_err() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        result
    }
}

fn discover(root: &Path, logger: &Arc<Mutex<Logger>>) -> io::Result<BTreeMap<String, Plugin>> {
    let mut manifests = Vec::new();
    collect_manifests(&root.join("plugins"), &mut manifests)?;
    let mut plugins = BTreeMap::new();
    for manifest_path in manifests {
        let folder = manifest_path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let relative = folder
            .strip_prefix(root.join("plugins"))
            .unwrap_or(Path::new(""))
            .to_path_buf();
        let text = fs::read_to_string(&manifest_path)?;
        let manifest = match serde_yaml_ng::from_str::<Manifest>(&text) {
            Ok(value) => value,
            Err(_) => {
                log(logger, "plugin_invalid", format!("manifest={}", manifest_path.display()));
                continue;
            }
        };
        let entry = folder.join(&manifest.entry);
        let data = root.join("data").join(&relative);
        let status = validate(&manifest, &entry);
        if plugins.contains_key(&manifest.id) {
            log(logger, "plugin_duplicate", format!("id={}", manifest.id));
            continue;
        }
        log(
            logger,
            "plugin_discovered",
            format!("id={} status={status} kind={}", manifest.id, manifest.kind),
        );
        plugins.insert(
            manifest.id.clone(),
            Plugin {
                manifest,
                folder,
                data,
                entry,
                status: status.into(),
                executor: None,
            },
        );
    }
    Ok(plugins)
}

fn collect_manifests(directory: &Path, output: &mut Vec<PathBuf>) -> io::Result<()> {
    if !directory.exists() {
        return Ok(());
    }
    for item in fs::read_dir(directory)? {
        let item = item?;
        let path = item.path();
        if item.file_type()?.is_dir() {
            collect_manifests(&path, output)?;
        } else if path.file_name().and_then(|name| name.to_str()) == Some("plugin.yml") {
            output.push(path);
        }
    }
    Ok(())
}

fn validate(manifest: &Manifest, entry: &Path) -> &'static str {
    let valid_id = !manifest.id.is_empty()
        && manifest.id.len() <= 96
        && manifest
            .id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_.".contains(&byte));
    let entry_name = Path::new(&manifest.entry);
    let single_file = entry_name.components().count() == 1
        && entry_name.components().all(|part| matches!(part, Component::Normal(_)));
    let common = valid_id
        && !manifest.name.trim().is_empty()
        && !manifest.version.trim().is_empty()
        && single_file
        && !manifest.actions.keys().any(|key| key.is_empty());
    let kind_ok = match manifest.kind.as_str() {
        "library" => {
            manifest.abi == Some(ABI)
                && manifest.protocol.is_none()
                && entry.extension().and_then(|value| value.to_str())
                    == Some(env::consts::DLL_EXTENSION)
        }
        "process" => manifest.protocol == Some(PROTOCOL) && manifest.abi.is_none(),
        _ => false,
    };
    let ui_ok = manifest.ui.as_ref().map_or(true, |ui| {
        ["native", "web", "both"].contains(&ui.kind.as_str())
            && manifest.actions.contains_key(&ui.open)
            && ui.close.as_ref().map_or(true, |action| manifest.actions.contains_key(action))
            && ui.url.as_ref().map_or(true, |action| manifest.actions.contains_key(action))
    });
    if !common || !kind_ok || !ui_ok || !entry.is_file() {
        return "invalid";
    }
    if manifest.platform != env::consts::OS || manifest.arch != env::consts::ARCH {
        "unsupported"
    } else {
        "available"
    }
}

fn root_from_args() -> io::Result<(PathBuf, bool)> {
    let mut root = None;
    let mut stdio = false;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--root" => root = Some(PathBuf::from(args.next().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "--root requires a path")
            })?)),
            "--stdio" => stdio = true,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "usage: plughelm --root PATH [--stdio]",
                ));
            }
        }
    }
    Ok((root.unwrap_or(env::current_dir()?), stdio))
}

fn response(id: u64, result: Result<Value, String>) -> ControlResponse {
    match result {
        Ok(result) => ControlResponse { id, ok: true, result: Some(result), error: None },
        Err(error) => ControlResponse { id, ok: false, result: None, error: Some(error) },
    }
}

fn handle(app: &mut App, request: ControlRequest) -> ControlResponse {
    let id = request.id;
    let result = match request.op.as_str() {
        "list" => serde_json::to_value(app.views()).map_err(|_| "encode_error".into()),
        "start" => app.start(request.plugin.as_deref().unwrap_or_default()).map(|_| json!(null)),
        "call" => app
            .call(
                request.plugin.as_deref().unwrap_or_default(),
                request.action.as_deref().unwrap_or_default(),
            )
            .map(|value| json!(value)),
        "stop" => app.stop(request.plugin.as_deref().unwrap_or_default()).map(|_| json!(null)),
        "exit" => Ok(json!(null)),
        _ => Err("unknown_operation".into()),
    };
    response(id, result)
}

fn run_stdio(mut app: App) -> io::Result<()> {
    let stdin = io::stdin();
    let mut output = BufWriter::new(io::stdout().lock());
    for line in stdin.lock().lines() {
        let line = line?;
        let request: ControlRequest = match serde_json::from_str(&line) {
            Ok(request) => request,
            Err(_) => {
                writeln!(output, "{{\"id\":0,\"ok\":false,\"error\":\"invalid_request\"}}")?;
                output.flush()?;
                continue;
            }
        };
        let exit = request.op == "exit";
        let result = handle(&mut app, request);
        serde_json::to_writer(&mut output, &result)?;
        output.write_all(b"\n")?;
        output.flush()?;
        if exit {
            break;
        }
    }
    let ids: Vec<String> = app.plugins.keys().cloned().collect();
    for id in ids {
        let _ = app.stop(&id);
    }
    log(&app.logger, "shutdown", "complete");
    Ok(())
}

fn main() -> io::Result<()> {
    let (root, stdio) = root_from_args()?;
    let app = App::load(&root)?;
    if stdio {
        run_stdio(app)
    } else {
        let mut output = BufWriter::new(io::stdout().lock());
        serde_json::to_writer_pretty(&mut output, &app.views())?;
        writeln!(output)
    }
}
