use crate::{
    Result,
    settings::{Source, address, valid_id},
};
use reqwest::blocking::Client;
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read, Write},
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
#[derive(Clone)]
pub(crate) enum Storage {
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
    pub(crate) fn open(source: &str, tag: Option<&str>) -> Result<Self> {
        let source = address(source)?;
        if let Some(repo) = source.strip_prefix("github:") {
            let http = Client::builder()
                .user_agent("PlugHelm-Update/1")
                .https_only(true)
                .connect_timeout(Duration::from_secs(2))
                .timeout(Duration::from_secs(5))
                .build()
                .map_err(|_| "无法初始化 HTTPS。")?;
            let channel = match tag {
                None => "latest/download".into(),
                Some(t) if simple(t) => format!("download/{t}"),
                _ => return Err("无效的发布标签。"),
            };
            Ok(Self::Github(
                http,
                format!("https://github.com/{repo}/releases/{channel}/"),
            ))
        } else {
            Ok(Self::Local(PathBuf::from(source)))
        }
    }
    pub(crate) fn read(&self, name: &str, limit: u64) -> Result<Vec<u8>> {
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
#[derive(Clone, Deserialize)]
pub(crate) struct Signed {
    pub manifest: String,
    pub signature: String,
}

pub(crate) fn verify_signed(index: &str, signature: &str, public: [u8; 32]) -> Result<[u8; 64]> {
    if index.len() > 65536 || signature.len() != 128 || !signature.is_ascii() {
        return Err("发布签名或清单长度无效。");
    }
    let mut sig = [0; 64];
    for (i, b) in sig.iter_mut().enumerate() {
        *b = u8::from_str_radix(&signature[i * 2..i * 2 + 2], 16).map_err(|_| "发布签名无效。")?;
    }
    UnparsedPublicKey::new(&ED25519, public)
        .verify(index.as_bytes(), &sig)
        .map_err(|_| "发布签名无效。")?;
    Ok(sig)
}

#[path = "ordinary.rs"]
mod ordinary;

enum Package {
    Signed {
        index: String,
        signature: [u8; 64],
        storage: Storage,
        blob: Option<Vec<u8>>,
    },
    Ordinary(Vec<u8>),
}
pub struct Candidate {
    package: Package,
    pub release: Release,
}
struct Feed {
    storage: Storage,
    catalog: BTreeMap<String, Signed>,
}
impl Feed {
    fn open(source: &str, tag: Option<&str>) -> Result<Self> {
        let storage = Storage::open(source, tag)?;
        let catalog = serde_json::from_slice(&storage.read("index.json", 1024 * 1024)?)
            .map_err(|_| "发布索引格式错误。")?;
        Ok(Self { storage, catalog })
    }
}
#[derive(Default)]
pub(crate) struct Batch {
    feeds: BTreeMap<String, Result<Feed>>,
    pub selected: Option<(Source, Box<Candidate>)>,
}
impl Batch {
    pub fn fetch(&mut self, id: &str, cfg: &Source) -> Result<Candidate> {
        cfg.validate(id)?;
        if let Some((expected, candidate)) = self.selected.take() {
            if &expected != cfg || candidate.release.id != id {
                return Err("安装来源已变化。");
            }
            return Ok(*candidate);
        }
        if cfg.public_key.is_empty() {
            return ordinary::find(&cfg.source, id);
        }
        let public = key(&cfg.public_key)?;
        let feed = self
            .feeds
            .entry(address(&cfg.source)?)
            .or_insert_with(|| Feed::open(&cfg.source, None))
            .as_ref()
            .map_err(|e| *e)?;
        Candidate::verify(id, public, feed)
    }
}
impl Candidate {
    pub fn fetch_at(id: &str, cfg: &Source, tag: Option<&str>) -> Result<Self> {
        cfg.validate(id)?;
        let public = key(&cfg.public_key)?;
        Self::verify(id, public, &Feed::open(&cfg.source, tag)?)
    }
    fn verify(id: &str, public: [u8; 32], feed: &Feed) -> Result<Self> {
        let Signed {
            manifest: index,
            signature,
        } = feed
            .catalog
            .get(id)
            .cloned()
            .ok_or("发布索引中没有此应用。")?;
        let sig = verify_signed(&index, &signature, public)?;
        let release: Release = serde_json::from_str(&index).map_err(|_| "发布清单格式错误。")?;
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
        Ok(Self {
            release,
            package: Package::Signed {
                blob: None,
                storage: feed.storage.clone(),
                index,
                signature: sig,
            },
        })
    }
    pub fn stage(&self, data: &Path, stopping: &std::sync::atomic::AtomicBool) -> Result<()> {
        let bytes;
        let blob = match &self.package {
            Package::Signed {
                blob: Some(blob), ..
            } => blob,
            Package::Signed { storage, .. } => {
                bytes = storage.read(&format!("{}.zip", self.release.id), 129 * 1024 * 1024)?;
                &bytes
            }
            Package::Ordinary(blob) => blob,
        };
        self.validate_zip(blob, Some((data, stopping)))
    }
    fn validate_zip(
        &self,
        blob: &[u8],
        target: Option<(&Path, &std::sync::atomic::AtomicBool)>,
    ) -> Result<()> {
        let mut zip = zip::ZipArchive::new(Cursor::new(blob)).map_err(|_| "ZIP 格式错误。")?;
        if matches!(self.package, Package::Signed { .. })
            && zip.len() != self.release.files.len() + 2
        {
            return Err("ZIP 文件表不匹配。");
        }
        let mut read = |name: &str, limit| {
            let file = zip.by_name(name).map_err(|_| "ZIP 缺少文件。")?;
            if !file.is_file() || file.is_symlink() || file.size() > limit {
                return Err("ZIP 文件类型或大小无效。");
            }
            capped(file, limit)
        };
        let prefix = match &self.package {
            Package::Signed {
                index, signature, ..
            } => {
                if read("release.json", 65536)? != index.as_bytes()
                    || read("release.sig", 64)? != *signature
                {
                    return Err("ZIP 与索引不一致，请重新检查更新。");
                }
                "app/"
            }
            Package::Ordinary(_) => "",
        };
        let package = if let Some((data, _)) = target {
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
            Some(package)
        } else {
            None
        };
        let mut left = 128 * 1024 * 1024;
        for (name, hash) in &self.release.files {
            if target.is_some_and(|(_, stop)| stop.load(std::sync::atomic::Ordering::Acquire)) {
                return Err("已停止。");
            }
            let bytes = read(
                &format!("{prefix}{name}"),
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
            if let Some(package) = &package {
                fs::File::create_new(package.join(name))
                    .and_then(|mut f| {
                        f.write_all(&bytes)?;
                        f.sync_all()
                    })
                    .map_err(|_| "候选文件写入失败。")?;
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Choice {
    pub label: String,
    pub hash: String,
    pub ordinary: bool,
}
pub(crate) enum Discovery {
    Choices(Vec<Choice>),
    Verified(String, Box<Candidate>),
}
pub(crate) fn discover(
    source: &str,
    selected: Option<&Choice>,
    pinned: Option<&str>,
) -> Result<Discovery> {
    let source = address(source)?;
    if pinned.is_none() {
        if let Some(choice) = selected {
            if choice.ordinary {
                let package =
                    ordinary::download(&source, choice)?.ok_or("所选 ZIP 不含适用的插件。")?;
                return Ok(Discovery::Verified(String::new(), Box::new(package)));
            }
        } else if let Some(items) = ordinary::choices(&source)? {
            return Ok(Discovery::Choices(items));
        }
    }
    let feed = Feed::open(&source, None)?;
    let Some(choice) = selected else {
        if feed.catalog.len() > 512 {
            return Err("仓库中的应用过多。");
        }
        let choices: Vec<_> = feed
            .catalog
            .iter()
            .filter_map(|(id, s)| {
                let release: Release = serde_json::from_str(&s.manifest).ok()?;
                (valid_id(id)
                    && release.platform == std::env::consts::OS
                    && release.id == *id
                    && release.files.contains_key("plugin.yml"))
                .then(|| Choice {
                    ordinary: false,
                    label: id.clone(),
                    hash: format!("{:x}", Sha256::digest(s.manifest.as_bytes())),
                })
            })
            .collect();
        if choices.is_empty() {
            return Err("没有适用的 Windows 插件。");
        }
        return Ok(Discovery::Choices(choices));
    };
    let id = choice.label.as_str();
    if !valid_id(id) || !feed.catalog.contains_key(id) {
        return Err("请重新读取仓库并选择插件。");
    }
    if choice.hash != format!("{:x}", Sha256::digest(feed.catalog[id].manifest.as_bytes())) {
        return Err("发布内容已变化，请重新读取仓库。");
    }
    let blob = feed.storage.read(&format!("{id}.zip"), 129 * 1024 * 1024)?;
    let mut zip = zip::ZipArchive::new(Cursor::new(&blob)).map_err(|_| "ZIP 格式错误。")?;
    let spec: serde_json::Value = serde_yaml_ng::from_slice(&capped(
        zip.by_name("app/plugin.yml")
            .map_err(|_| "缺少应用清单。")?,
        65536,
    )?)
    .map_err(|_| "清单无效。")?;
    let meta = &spec["metadata"];
    let public = meta["distribution.ed25519"]
        .as_str()
        .ok_or("发行包缺少签名信息。")?;
    let declared = address(
        meta["distribution.source"]
            .as_str()
            .ok_or("缺少仓库声明。")?,
    )?;
    if !source.eq_ignore_ascii_case(&declared) {
        return Err("发布仓库与插件声明不一致。");
    }
    if pinned.is_some_and(|k| !k.eq_ignore_ascii_case(public)) {
        return Err("仓库签名密钥已变化，未添加。");
    }
    let mut candidate = Candidate::verify(id, key(public)?, &feed)?;
    candidate.validate_zip(&blob, None)?;
    drop(zip);
    if let Package::Signed { blob: cached, .. } = &mut candidate.package {
        *cached = Some(blob);
    }
    Ok(Discovery::Verified(public.into(), Box::new(candidate)))
}
