//! Distribution checks are separate from ordinary App revisions. Only this
//! installation's own signed release can supply the offline maintenance binary.
use crate::{
    Result,
    service::{App, Job, Report, STOP},
    source::{Signed, Storage, key, simple, verify_signed},
};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read, Write},
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    sync::atomic::Ordering,
};

#[derive(Deserialize)]
struct Platform {
    version: String,
    platform: String,
    archive: String,
    sha256: String,
    helper: String,
    helper_sha256: String,
}

pub fn execute(data: &Path, app: &App, job: Job) -> Result<Report> {
    let id = &app.id;
    let local: serde_json::Value = serde_yaml_ng::from_slice(
        &fs::read(data.with_file_name("app").join("plugin.yml"))
            .map_err(|_| "无法读取本机更新器清单。")?,
    )
    .map_err(|_| "更新器清单无效。")?;
    let builtin: serde_json::Value =
        serde_yaml_ng::from_str(include_str!("../plugin.yml")).unwrap();
    if local["id"] != *id || local["metadata"] != builtin["metadata"] || app.status != "ready" {
        return Err("此发布源不属于当前更新器。");
    }
    if matches!(job, Job::Remove | Job::Rollback) {
        return Err("平台组件不能单独移除。");
    }
    let cfg = app.declared().ok_or("缺少平台发布源。")?;
    if cfg.source != builtin["metadata"]["distribution.source"]
        || cfg.public_key != builtin["metadata"]["distribution.ed25519"]
    {
        return Err("平台来源不匹配。");
    }
    let storage = Storage::open(&cfg.source, None)?;
    let descriptor = storage.read("platform.json", 65536)?;
    let signed: Signed = serde_json::from_slice(&descriptor).map_err(|_| "平台索引格式错误。")?;
    verify_signed(&signed.manifest, &signed.signature, key(&cfg.public_key)?)?;
    let release: Platform = serde_json::from_str(&signed.manifest).map_err(|_| "平台清单无效。")?;
    let parse = |s: &str| Version::parse(s).map_err(|_| "平台版本无效。");
    let new = parse(&release.version)?;
    if release.platform != "windows"
        || !simple(&release.helper)
        || !release.helper.ends_with(".exe")
        || !new.pre.is_empty()
    {
        return Err("平台包不匹配。");
    }
    if new.cmp_precedence(&parse(&app.version)?).is_le() {
        return Ok(Report::new(
            id,
            "已是最新",
            format!("主程序和更新器 {}，未发现更新。", app.version),
        ));
    }
    if matches!(job, Job::Check | Job::Schedule) {
        return Ok(Report::new(
            id,
            &format!("→ {new}"),
            format!("主程序、运行时和更新器可一起升级到 {new}。"),
        ));
    }
    let archive = storage.read(&release.archive, 128 * 1024 * 1024)?;
    if format!("{:x}", Sha256::digest(&archive)) != release.sha256 {
        return Err("基础包校验失败。");
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(&archive)).map_err(|_| "基础包损坏。")?;
    let mut helper = Vec::new();
    zip.by_name(&release.helper)
        .map_err(|_| "缺少升级工具。")?
        .take(16 * 1024 * 1024)
        .read_to_end(&mut helper)
        .map_err(|_| "无法解压升级工具。")?;
    if format!("{:x}", Sha256::digest(&helper)) != release.helper_sha256
        || STOP.load(Ordering::Acquire)
    {
        return Err("升级工具校验失败或已停止。");
    }
    let root = std::env::current_exe().map_err(|_| "无法定位平台。")?;
    let root = root.parent().ok_or("无法定位平台目录。")?;
    let dir = data.join(format!("upgrade-{new}-{}", std::process::id()));
    let stage = || -> std::io::Result<()> {
        fs::create_dir_all(data)?;
        if data.canonicalize()? != data {
            return Err(std::io::Error::other("linked data"));
        }
        fs::create_dir(&dir)?;
        for (name, bytes) in [
            ("platform.json", &descriptor),
            (&release.archive[..], &archive),
            (&release.helper[..], &helper),
        ] {
            let mut f = fs::File::create_new(dir.join(name))?;
            f.write_all(bytes)?;
            f.sync_all()?;
        }
        let mut child = Command::new(dir.join(&release.helper))
            .arg(root.canonicalize()?)
            .arg(std::process::id().to_string())
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x08000000)
            .spawn()?;
        // Don't announce queueing until the helper holds the Manager handle.
        for _ in 0..150 {
            if dir.join("ready").is_file() {
                return Ok(());
            }
            if child.try_wait()?.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        Err(std::io::Error::other("handoff failed"))
    };
    stage().map_err(|_| "无法暂存或启动升级工具。")?;
    Ok(Report::new(
        id,
        "已排队",
        "请正常退出 PlugHelm。升级成功后将自动重启。",
    ))
}
