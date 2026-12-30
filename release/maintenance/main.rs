//! One-shot Windows distribution tool: no service, no socket, no plugin loading.

mod offline;
use plughelm_protocol::catalog::{digest, scan};
use ring::signature::{ED25519, UnparsedPublicKey};
use semver::Version;
use serde_json::Value;
use std::{
    env, fs,
    io::{Cursor, Read},
    path::Path,
    process::{Command, Stdio},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{Diagnostics::ToolHelp::*, Threading::*},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn wait_manager(runtime: u32, stage: &Path) -> Result<()> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Err("process snapshot".into());
        }
        let mut row = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as _,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snapshot, &mut row);
        while ok != 0 && row.th32ProcessID != runtime {
            ok = Process32NextW(snapshot, &mut row);
        }
        CloseHandle(snapshot);
        if ok == 0 {
            return Err("runtime already gone".into());
        }
        let h = OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            row.th32ParentProcessID,
        );
        if h.is_null() {
            return Err("manager unavailable".into());
        }
        if let Err(e) = fs::File::create_new(stage.join("ready")) {
            CloseHandle(h);
            return Err(e.into());
        }
        let mut code = 1;
        let done = WaitForSingleObject(h, INFINITE) == WAIT_OBJECT_0
            && GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        if !done || code != 0 {
            return Err("unclean exit".into());
        }
    }
    Ok(())
}
fn decode(s: &str, n: usize) -> Result<Vec<u8>> {
    if s.len() != n * 2 || !s.is_ascii() {
        return Err("invalid encoding".into());
    }
    Ok((0..n)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16))
        .collect::<std::result::Result<_, _>>()?)
}
fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str().ok_or_else(|| "missing field".into())
}
fn run(root: &Path, stage: &Path, runtime: Option<u32>) -> Result<()> {
    let trust: Value = serde_yaml_ng::from_str(include_str!("../collections/PlugHelm-Base.yml"))?;
    let key = text(&trust["sources"]["base"], "public_key")?;
    let descriptor: Value = serde_json::from_slice(&fs::read(stage.join("platform.json"))?)?;
    let raw = text(&descriptor, "manifest")?;
    UnparsedPublicKey::new(&ED25519, decode(key, 32)?)
        .verify(
            raw.as_bytes(),
            &decode(text(&descriptor, "signature")?, 64)?,
        )
        .map_err(|_| "invalid signature")?;
    let m: Value = serde_json::from_str(raw)?;
    let version = Version::parse(text(&m, "version")?)?;
    if m["platform"] != "windows"
        || !version.pre.is_empty()
        || m["helper"] != "update.exe"
        || m["helper_sha256"] != digest(&fs::read(env::current_exe()?)?)
    {
        return Err("wrong installer".into());
    }
    let archive = stage.join(text(&m, "archive")?);
    if archive.parent() != Some(stage) {
        return Err("invalid archive".into());
    }
    if let Some(pid) = runtime {
        wait_manager(pid, stage)?;
    }
    let bytes = fs::read(archive)?;
    if m["sha256"] != digest(&bytes) {
        return Err("invalid archive digest".into());
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut file = |name: &str| -> Result<Vec<u8>> {
        let mut item = zip.by_name(name)?;
        if !item.is_file() || item.size() > 64 * 1024 * 1024 {
            return Err("bad entry".into());
        }
        let mut buf = vec![];
        item.read_to_end(&mut buf)?;
        Ok(buf)
    };
    let prefix = format!("plugins/{}/app/", text(&m, "path")?);
    let manifest = file(&format!("{prefix}plugin.yml"))?;
    let app: Value = serde_yaml_ng::from_slice(&manifest)?;
    let id = text(&app, "id")?;
    let apps = scan(root)?;
    let current = apps
        .iter()
        .find(|a| a.id == id && a.status == "authorized")
        .ok_or("updater unavailable")?;
    if current
        .metadata
        .get("distribution.ed25519")
        .map(String::as_str)
        != Some(key)
        || Version::parse(text(&app, "version")?)? != version
        || Version::parse(&current.version)?
            .cmp_precedence(&version)
            .is_ge()
    {
        return Err("publisher or version mismatch".into());
    }
    for field in ["distribution.ed25519", "distribution.source"] {
        if current.metadata.get(field).map(String::as_str) != app["metadata"][field].as_str() {
            return Err("publisher changed".into());
        }
    }
    let module = file(&format!("{prefix}{}", text(&app, "entry")?))?;
    let mut binaries = vec![];
    for name in ["plughelm.exe", "plughelm-runtime.exe"] {
        binaries.push((name, file(name)?));
    }
    // Run from staging. Only installations that ship a local helper keep one.
    if root.join("update.exe").try_exists()? {
        let helper = file("update.exe")?;
        if digest(&helper) != m["helper_sha256"] {
            return Err("helper mismatch".into());
        }
        binaries.push(("update.exe", helper));
    }
    offline::install(root, id, manifest, module, binaries)?;
    if runtime.is_some() {
        Command::new(root.join("plughelm.exe"))
            .arg("--run")
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let root = fs::canonicalize(args.next().ok_or("missing installation path")?)?;
    let stage = env::current_exe()?
        .parent()
        .ok_or("missing directory")?
        .canonicalize()?;
    let pid = args
        .next()
        .map(|v| v.to_string_lossy().parse::<u32>())
        .transpose()?;
    let result = run(&root, &stage, pid);
    let _ = fs::write(
        stage.join("result.txt"),
        match &result {
            Ok(()) => "ok".into(),
            Err(e) => format!("error: {e}"),
        },
    );
    result
}
