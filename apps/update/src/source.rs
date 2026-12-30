use crate::{Result, settings::Source};
use reqwest::blocking::Client;
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub id: String,
    pub version: String,
    pub platform: String,
    pub files: BTreeMap<String, String>,
}
#[derive(Deserialize)]
struct Manifest {
    id: String,
    version: String,
    platform: String,
    entry: String,
    abi: u32,
    mode: String,
}

pub fn key(s: &str) -> Result<[u8; 32]> {
    if s.len() != 64 || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("请输入 64 位十六进制 Ed25519 公钥。");
    }
    Ok(std::array::from_fn(|i| {
        u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()
    }))
}
pub fn simple(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with('.')
        && !s.ends_with('.')
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}
enum Storage {
    Local(PathBuf),
    Github(Client, String),
}
fn capped(stream: impl Read, limit: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    stream
        .take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|_| "读取包文件失败。")?;
    if data.len() as u64 > limit {
        return Err("文件超过允许大小。");
    }
    Ok(data)
}
impl Storage {
    fn open(source: &str, id: &str) -> Result<Self> {
        if let Some(repo) = source.strip_prefix("github:") {
            let http = Client::builder()
                .user_agent("PlugHelm-Update/1")
                .https_only(true)
                .connect_timeout(Duration::from_secs(2))
                .timeout(Duration::from_millis(3200))
                .build()
                .map_err(|_| "无法初始化 HTTPS。")?;
            Ok(Self::Github(
                http,
                format!("https://github.com/{repo}/releases/latest/download/{id}."),
            ))
        } else {
            Ok(Self::Local(PathBuf::from(source)))
        }
    }
    fn read(&self, name: &str, limit: u64) -> Result<Vec<u8>> {
        if !simple(name) {
            return Err("无效文件名。");
        }
        match self {
            Self::Local(dir) => {
                let p = dir.join(name);
                if !p.symlink_metadata().is_ok_and(|m| m.is_file()) {
                    return Err("本地包缺少文件，或使用了链接。");
                }
                capped(fs::File::open(p).map_err(|_| "无法打开本地包。")?, limit)
            }
            Self::Github(client, base) => {
                let r = client
                    .get(format!("{base}{name}"))
                    .send()
                    .map_err(|_| "无法连接 GitHub，请检查网络。")?;
                if r.status() == reqwest::StatusCode::NOT_FOUND {
                    return Err("此仓库暂无该应用的公开发布包。");
                }
                let r = r
                    .error_for_status()
                    .map_err(|_| "无法读取 GitHub 发行附件。")?;
                capped(r, limit)
            }
        }
    }
}
pub struct Candidate {
    pub release: Release,
    storage: Storage,
}
impl Candidate {
    pub fn fetch(id: &str, cfg: &Source) -> Result<Self> {
        cfg.validate(id)?;
        if cfg.source.is_empty() {
            return Err("没有可用的更新来源。");
        }
        let storage = Storage::open(&cfg.source, id)?;
        let bytes = storage.read("release.json", 65536)?;
        if cfg.public_key.is_empty() {
            return Err("已找到发布索引，但本机应用未附带发行公钥，无法验证。");
        }
        let sig = storage.read("release.sig", 64)?;
        UnparsedPublicKey::new(&ED25519, key(&cfg.public_key)?)
            .verify(&bytes, &sig)
            .map_err(|_| "发布签名无效。")?;
        let release: Release = serde_json::from_slice(&bytes).map_err(|_| "发布清单格式错误。")?;
        if release.id != id
            || release.platform != std::env::consts::OS
            || release.files.len() > 64
            || !release.files.contains_key("plugin.yml")
            || release
                .files
                .iter()
                .any(|(n, h)| !simple(n) || key(h).is_err())
        {
            return Err("包身份、平台或文件表不匹配。");
        }
        Ok(Self { release, storage })
    }
    pub fn stage(&self, data: &Path, stopping: &std::sync::atomic::AtomicBool) -> Result<()> {
        let out = data.join("outbox");
        let package = out.join(&self.release.id);
        for dir in [data, &out, &package] {
            if !dir.exists() {
                fs::create_dir(dir).map_err(|_| "无法创建候选目录。")?;
            }
            if !dir
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir() && !m.is_symlink())
                || dir.canonicalize().ok().as_deref() != Some(dir)
            {
                return Err("候选目录不能使用链接。");
            }
        }
        for file in fs::read_dir(&package).map_err(|_| "无法读取候选目录。")? {
            fs::remove_file(file.map_err(|_| "无法读取候选文件。")?.path())
                .map_err(|_| "无法清理旧候选。")?;
        }
        let mut left = 128 * 1024 * 1024;
        for (name, hash) in &self.release.files {
            if stopping.load(std::sync::atomic::Ordering::Acquire) {
                return Err("已停止。");
            }
            let bytes = self.storage.read(
                name,
                if name == "plugin.yml" {
                    left.min(65536)
                } else {
                    left
                },
            )?;
            left -= bytes.len() as u64;
            if format!("{:x}", Sha256::digest(&bytes)) != *hash {
                return Err("文件摘要不匹配，未提交。");
            }
            if name == "plugin.yml" {
                let m: Manifest =
                    serde_yaml_ng::from_slice(&bytes).map_err(|_| "应用清单无效。")?;
                if m.id != self.release.id
                    || m.version != self.release.version
                    || m.platform != self.release.platform
                    || m.abi != 1
                    || m.mode != "resident"
                    || !self.release.files.contains_key(&m.entry)
                    || !m.entry.ends_with(std::env::consts::DLL_SUFFIX)
                {
                    return Err("应用清单与发布内容不一致。");
                }
            }
            fs::File::create_new(package.join(name))
                .and_then(|mut f| {
                    f.write_all(&bytes)?;
                    f.sync_all()
                })
                .map_err(|_| "候选文件写入失败。")?;
        }
        Ok(())
    }
}
