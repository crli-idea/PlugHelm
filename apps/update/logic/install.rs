use crate::{
    plan::{CORE, Change, covers, paths},
    repository::fetch,
};
use anyhow::{Context, Result, bail, ensure};
use plughelm_sdk::{LIST, START_INSTANCE, STOP_INSTANCE, Session};
use plughelm_tree::{Node, component};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Emit YAML using JSON-escaped scalars, four-space indentation and no implicit key coercions.
pub fn encode(value: &Value) -> String {
    /// Recursively write map and list levels without changing scalar strings.
    fn emit(value: &Value, level: usize, out: &mut String) {
        let mut line = |key: String, v: &Value| {
            out.push_str(&"    ".repeat(level));
            out.push_str(&key);
            if v.as_object().is_some_and(|a| !a.is_empty())
                || v.as_array().is_some_and(|a| !a.is_empty())
            {
                out.push('\n');
                emit(v, level + 1, out);
            } else {
                out.push(' ');
                out.push_str(&v.to_string());
                out.push('\n')
            }
        };
        match value {
            Value::Object(m) => {
                for (k, v) in m {
                    line(format!("{}:", serde_json::to_string(k).unwrap()), v)
                }
            }
            Value::Array(a) => {
                for v in a {
                    line("-".into(), v)
                }
            }
            _ => unreachable!(),
        }
    }
    let mut out = String::new();
    emit(value, 0, &mut out);
    if out.is_empty() {
        out.push_str("children: []\n")
    }
    out
}

/// Validate the complete download before opening it; only create regular files in the new staging directory.
pub fn unpack(data: &[u8], digest: &str, dir: &Path) -> Result<()> {
    ensure!(
        format!("{:x}", Sha256::digest(data)).eq_ignore_ascii_case(digest),
        "ZIP SHA-256 不一致"
    );
    let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
    ensure!(zip.len() <= 16384, "文件过多");
    fs::create_dir(dir)?;
    let mut budget = 1024 * 1024 * 1024u64;
    for i in 0..zip.len() {
        let file = zip.by_index(i)?;
        let name = file.name().trim_end_matches('/');
        ensure!(
            name.split('/').all(component) && !file.is_symlink(),
            "无效的包路径"
        );
        if file.is_dir() {
            continue;
        }
        let dest = dir.join(name);
        fs::create_dir_all(dest.parent().unwrap())?;
        let written = std::io::copy(&mut file.take(budget + 1), &mut fs::File::create_new(dest)?)?;
        budget = budget.checked_sub(written).context("解压超限")?;
    }
    Ok(())
}

/// Check each installed entry and inherited program subtree before stopping any running instance.
fn validate(node: &Node, dir: &Path) -> Result<()> {
    if !node.text("entry").is_empty() {
        ensure!(
            node.text("platform") == std::env::consts::OS
                && node.text("arch") == std::env::consts::ARCH
                && node.fields.get("abi") == Some(&json!(1))
                && node.text("mode") == "resident",
            "不支持的平台或 ABI"
        );
        ensure!(
            dir.join(node.text("entry")).is_file(),
            "缺少入口 {}",
            node.text("entry")
        );
    } else {
        ensure!(!node.children.is_empty(), "缺少入口")
    }
    for c in &node.children {
        validate(c, &dir.join(c.folder()))?;
    }
    Ok(())
}

/// Relocate only the staged children to their existing paths, including directory swaps.
fn align(dir: &Path, src: &Node, dst: &Node) -> Result<()> {
    let mut moves = vec![];
    for (from, to) in src.children.iter().zip(&dst.children) {
        let path = dir.join(from.folder());
        align(&path, from, to)?;
        if from.folder() != to.folder() {
            let tmp = tempfile::tempdir_in(dir)?;
            fs::rename(&path, tmp.path().join("item"))?;
            moves.push((tmp, dir.join(to.folder())));
        }
    }
    for (tmp, dest) in moves {
        ensure!(!dest.try_exists()?, "目录冲突");
        fs::rename(tmp.path().join("item"), dest)?;
    }
    Ok(())
}

/// Keep both paths in the private job directory until all selected targets and the manifest have committed.
#[derive(Serialize, Deserialize)]
struct Swap {
    dest: PathBuf,
    stage: Option<PathBuf>,
    backup: PathBuf,
}
#[derive(Serialize, Deserialize)]
pub struct Job {
    pub manager: PathBuf,
    pub before: String,
    pub after: String,
    swaps: Vec<Swap>,
    start: Vec<String>,
    stop: Vec<String>,
}

/// Reject redirected ancestors; do not allow a package to reach a sibling or the data tree.
fn destination(root: &Path, relative: &Path) -> Result<PathBuf> {
    let mut dest = root.to_owned();
    for part in relative {
        ensure!(component(part.to_str().unwrap_or_default()), "路径无效");
        dest.push(part);
        if dest.try_exists()? {
            ensure!(dest.canonicalize()? == dest, "目标是目录联接或链接")
        }
    }
    Ok(dest)
}
impl Job {
    /// If undo was interrupted, never remove the only remaining copies.
    pub fn needs_recovery(&self) -> bool {
        self.swaps.iter().any(|s| s.backup.exists())
    }
    /// Delete exclusively owned backup directories after a successful restart.
    pub fn clean(&self, dir: &Path) -> std::io::Result<()> {
        for item in &self.swaps {
            if item.backup.parent() == Some(dir) && item.backup.exists() {
                if item.backup.is_dir() {
                    fs::remove_dir_all(&item.backup)?
                } else {
                    fs::remove_file(&item.backup)?
                }
            }
        }
        Ok(())
    }
    /// Prepare all ZIPs before any mutation. Core is limited to the existing executable set.
    pub fn prepare(
        manager: PathBuf,
        before: String,
        next: &Node,
        changes: &[Change],
        stage: &Path,
        urls: &BTreeMap<String, String>,
        running: &[String],
    ) -> Result<Self> {
        let root = manager.parent().context("缺少安装目录")?.to_owned();
        let after = encode(&serde_json::to_value(next)?);
        ensure!(
            &serde_yaml_ng::from_str::<Node>(&after)? == next,
            "清单无法往返解析"
        );
        let affected = |id: &str| changes.iter().any(|c| covers(&c.key, id));
        let stop = running.iter().filter(|k| affected(k)).cloned().collect();
        let include_core = changes.iter().any(|c| c.key == CORE);
        let start = paths(next)?
            .into_keys()
            .filter(|k| {
                (affected(k) || (include_core && running.contains(k)))
                    && !next.find(k).unwrap().text("entry").is_empty()
            })
            .collect();
        let mut job = Self {
            manager,
            before,
            after,
            stop,
            start,
            swaps: vec![],
        };
        let prior: Node = serde_yaml_ng::from_str(&job.before)?;
        for (i, c) in changes.iter().enumerate() {
            let dir = stage.join(format!("new{i}"));
            if let Some(node) = &c.node {
                let asset = node.text("asset");
                ensure!(component(asset) && asset.ends_with(".zip"), "文件名无效");
                let base = urls
                    .get(&crate::repository::source(node.text("source"))?)
                    .context("unknown Release source")?;
                unpack(
                    &fetch(&format!("{base}/{asset}"), 256 * 1024 * 1024)?,
                    node.text("sha256"),
                    &dir,
                )?;
                if c.key == CORE {
                    for file in node.fields["files"]
                        .as_array()
                        .context("核心文件列表无效")?
                    {
                        let name = file.as_str().context("文件名无效")?;
                        ensure!(
                            component(name)
                                && (std::env::consts::EXE_SUFFIX.is_empty()
                                    || name.ends_with(std::env::consts::EXE_SUFFIX))
                                && dir.join(name).is_file(),
                            "缺少核心程序"
                        );
                        let dest = destination(&root, Path::new(name))?;
                        ensure!(dest.is_file(), "核心路径无效");
                        job.add(dest, Some(dir.join(name)), stage);
                    }
                    continue;
                }
                validate(node, &dir)?;
                align(&dir, node, next.find(&c.key).context("目标节点缺失")?)?;
            }
            let dest = destination(&root, &Path::new("plugins").join(&c.path))?;
            ensure!(
                prior.find(&c.key).is_some() || !dest.try_exists()?,
                "安装位置已被占用"
            );
            job.add(dest, c.node.as_ref().map(|_| dir), stage);
        }
        Ok(job)
    }
    /// Pair each original location with a distinct fallback, including removals.
    fn add(&mut self, dest: PathBuf, stage: Option<PathBuf>, dir: &Path) {
        self.swaps.push(Swap {
            dest,
            stage,
            backup: dir.join(format!("old{}", self.swaps.len())),
        })
    }
    /// Commit through Manager only, conditional on the exact text that was read.
    fn commit(&self, expected: &str, next: &str) -> Result<()> {
        let mut p = Command::new(&self.manager)
            .arg("--commit-tree")
            .stdin(Stdio::piped())
            .spawn()?;
        p.stdin.take().unwrap().write_all(&serde_json::to_vec(
            &json!({"expected":expected,"next":next}),
        )?)?;
        ensure!(p.wait()?.success(), "Manager 拒绝提交，请刷新");
        Ok(())
    }
    /// Stop only affected running instances. Undo directory exchanges in reverse order on any failure.
    pub fn apply(&self, session: Option<Session>) -> Result<()> {
        ensure!(
            fs::read_to_string(self.manager.parent().unwrap().join("data/plugin.yml"))?
                == self.before,
            "清单已被修改，请重新检查"
        );
        let mut stopped = vec![];
        let mut started = vec![];
        let mut count = 0;
        let mut committed = false;
        let result = (|| -> Result<()> {
            if let Some(host) = session {
                for id in &self.stop {
                    request(host, STOP_INSTANCE, id)?;
                    stopped.push(id);
                }
            }
            for item in &self.swaps {
                if item.dest.try_exists()? {
                    fs::rename(&item.dest, &item.backup)?;
                }
                count += 1;
                if let Some(src) = &item.stage {
                    fs::create_dir_all(item.dest.parent().unwrap())?;
                    fs::rename(src, &item.dest)?;
                }
            }
            self.commit(&self.before, &self.after)?;
            committed = true;
            if let Some(host) = session {
                for id in &self.start {
                    request(host, START_INSTANCE, id)?;
                    started.push(id);
                }
                request(host, LIST, "")?;
            } else {
                self.probe()?;
            }
            Ok(())
        })();
        if result.is_err() {
            if let Some(host) = session {
                for id in started.into_iter().rev() {
                    request(host, STOP_INSTANCE, id)?;
                }
            }
            for item in self.swaps[..count].iter().rev() {
                if let Some(src) = &item.stage
                    && !src.exists()
                {
                    fs::rename(&item.dest, src)?;
                }
                if item.backup.exists() {
                    fs::rename(&item.backup, &item.dest)?;
                }
            }
            if committed {
                self.commit(&self.after, &self.before)?;
            }
            if let Some(host) = session {
                for id in stopped {
                    request(host, START_INSTANCE, id)?;
                }
                request(host, LIST, "")?;
            }
        }
        result
    }
    /// Verify restart using the public pipe before handing control to the new desktop session.
    fn probe(&self) -> Result<()> {
        let mut child = Command::new(&self.manager)
            .arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        input.write_all(b"PH\x01\x01\0\0\0\x01\0\0\0\0PH\x01\x04\0\0\0\x02\0\0\0\0")?;
        drop(input);
        let mut bytes = vec![];
        output.read_to_end(&mut bytes)?;
        ensure!(
            child.wait()?.success() && bytes.len() >= 24 && bytes[3] == 128,
            "新会话无法启动"
        );
        let rows: Vec<Value> = serde_json::from_slice(&bytes[12..bytes.len() - 12])?;
        for id in &self.start {
            ensure!(
                rows.iter()
                    .any(|v| v["id"] == *id && v["status"] == "ready"),
                "启动失败：{id}"
            );
        }
        Ok(())
    }
}
/// Bound lifecycle retries to short busy periods; never force-unload a running DLL.
pub fn request(host: Session, op: u8, id: &str) -> Result<String> {
    let end = Instant::now() + Duration::from_secs(2);
    loop {
        match host.request(op, id) {
            Ok(value) => return Ok(value),
            Err("目标正忙，请稍后再试") if Instant::now() < end => {
                std::thread::sleep(Duration::from_millis(40))
            }
            Err(e) => bail!("{id}: {e}"),
        }
    }
}
