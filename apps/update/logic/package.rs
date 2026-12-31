//! Package validation and extraction, independent of transport and UI.
use crate::Result;
use crate::remote::{Candidate, Release, repo, safe};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read},
    path::Path,
};
use zip::ZipArchive;

#[derive(Deserialize)]
struct Manifest {
    id: String,
    version: Version,
    platform: String,
    abi: u32,
    entry: String,
    metadata: BTreeMap<String, String>,
}

/// 校验压缩包与文件摘要，只向暂存目录解包，拒绝不符合声明的内容。
pub(super) fn unpack(data: &[u8], c: &Candidate, dir: &Path) -> Result<()> {
    let mut zip = ZipArchive::new(Cursor::new(data))?;
    let index = zip
        .by_name("release.json")
        .map_err(|_| "缺少 release.json")?;
    let info: Release = serde_json::from_reader(index.take(1 << 20))?;
    let core = info.core();
    if info != c.info
        || zip.len() != info.files.len() + 1
        || core == info.files.contains_key("plugin.yml")
    {
        return Err("压缩包与发布索引不符".into());
    }
    fs::create_dir(dir)?;
    let mut remaining = 128u64 << 20;
    for (name, hash) in &info.files {
        if !name.split('/').all(safe) || (core && name.contains('/')) {
            return Err("文件名无效".into());
        }
        let prefix = if core { "" } else { "app/" };
        let path = format!("{prefix}{name}");
        let file = zip.by_name(&path).map_err(|_| "缺少文件")?;
        let mut bytes = Vec::new();
        file.take(remaining + 1).read_to_end(&mut bytes)?;
        remaining = remaining
            .checked_sub(bytes.len() as u64)
            .ok_or("解压文件过大")?;
        if format!("{:x}", Sha256::digest(&bytes)) != *hash {
            return Err(format!("SHA-256 不符：{name}").into());
        }
        validate_file(name, &bytes, c)?;
        write_resource(dir, name, &bytes)?;
    }
    Ok(())
}
/// 检查路径仍位于资源根目录内，再写入资源文件。
fn write_resource(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let root = dir.canonicalize()?;
    let target = root.join(name);
    let parent = target.parent().ok_or("无效文件路径")?;
    fs::create_dir_all(parent)?;
    if parent.canonicalize()? != parent {
        return Err("资源路径越界".into());
    }
    let mut out = fs::File::create_new(target)?;
    Ok(std::io::Write::write_all(&mut out, bytes)?)
}

/// 按文件类型复核解包内容与候选包信息。
fn validate_file(name: &str, bytes: &[u8], c: &Candidate) -> Result<()> {
    if name == "plugin.yml" {
        validate_manifest(bytes, c)?;
    }
    if name == "core.json" {
        let core: serde_json::Value = serde_json::from_slice(bytes)?;
        if core["id"] != c.info.id
            || core["version"] != c.info.version.to_string()
            || core["platform"] != c.info.platform
            || core["arch"] != std::env::consts::ARCH
            || !repo(core["source"].as_str().unwrap_or(""))?.eq_ignore_ascii_case(&c.repo)
        {
            return Err("Core 版本、平台或来源不匹配".into());
        }
    }
    Ok(())
}
/// 解析应用清单，核对标识、版本和入口声明。
fn validate_manifest(bytes: &[u8], c: &Candidate) -> Result<()> {
    let m: Manifest = serde_yaml_ng::from_slice(bytes)?;
    let source = m.metadata.get("distribution.source").ok_or("未声明来源")?;
    if m.id != c.info.id
        || m.version != c.info.version
        || m.platform != c.info.platform
        || m.abi != 1
        || !m.entry.ends_with(".dll")
        || !c.info.files.contains_key(&m.entry)
        || !repo(source)?.eq_ignore_ascii_case(&c.repo)
    {
        return Err("插件身份、版本、入口或来源不匹配".into());
    }
    Ok(())
}

#[cfg(test)]
#[path = "../test/package.rs"]
mod tests;
