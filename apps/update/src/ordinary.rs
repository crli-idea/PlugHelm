//! Ordinary releases: a flat ZIP, one plugin.yml and its native DLL.
use super::{Candidate, Manifest, Package, Release, Storage, capped, simple, valid_id};
use crate::Result;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Cursor,
};

#[derive(Deserialize)]
struct Asset {
    name: String,
    digest: Option<String>,
}
// Public release pages also expose asset SHA-256 when the API is rate limited.
fn web_assets(client: &reqwest::blocking::Client, repo: &str) -> Result<Vec<Asset>> {
    let error = "无法读取 GitHub 正式版附件。";
    let base = format!("https://github.com/{repo}/releases");
    let get = |url: &str| {
        client
            .get(url)
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|_| error)
    };
    let latest = get(&format!("{base}/latest"))?;
    let tag = latest
        .url()
        .path()
        .split_once("/releases/tag/")
        .ok_or(error)?
        .1;
    if !simple(tag) {
        return Err(error);
    }
    let page = get(&format!("{base}/expanded_assets/{tag}"))?;
    let html = String::from_utf8(capped(page, 2 * 1024 * 1024)?).map_err(|_| error)?;
    let marker = format!("/releases/download/{tag}/");
    let mut out = Vec::new();
    for row in html.split("</li>") {
        let Some((_, item)) = row.split_once(&marker) else {
            continue;
        };
        let name = item.split_once('"').ok_or(error)?.0;
        if simple(name) {
            let digest = item
                .split_once(">sha256:")
                .and_then(|(_, s)| s.split_once('<'))
                .map(|(hash, _)| format!("sha256:{hash}"));
            out.push(Asset {
                name: name.into(),
                digest,
            });
        }
    }
    if out.is_empty() {
        return Err(error);
    }
    Ok(out)
}
fn assets(store: &Storage) -> Result<Vec<Asset>> {
    match store {
        Storage::Local(dir) => fs::read_dir(dir)
            .map_err(|_| "无法打开来源目录。")?
            .map(|f| {
                f.map(|f| Asset {
                    name: f.file_name().to_string_lossy().into_owned(),
                    digest: None,
                })
                .map_err(|_| "无法读取来源目录。")
            })
            .collect(),
        Storage::Github(client, base) => {
            let repo = base
                .strip_prefix("https://github.com/")
                .and_then(|s| s.split_once("/releases/"))
                .ok_or("无效的仓库。")?
                .0;
            #[derive(Deserialize)]
            struct Latest {
                assets: Vec<Asset>,
            }
            let reply = client
                .get(format!(
                    "https://api.github.com/repos/{repo}/releases/latest"
                ))
                .send()
                .map_err(|_| "无法连接 GitHub。")?;
            if reply.status() == reqwest::StatusCode::NOT_FOUND {
                return Err("该仓库没有公开正式版。");
            }
            if matches!(reply.status().as_u16(), 403 | 429) {
                return web_assets(client, repo);
            }
            if !reply.status().is_success() {
                return Err("GitHub 暂时无法列出附件，请稍后重试。");
            }
            Ok(
                serde_json::from_slice::<Latest>(&capped(reply, 2 * 1024 * 1024)?)
                    .map_err(|_| "GitHub 发布信息异常。")?
                    .assets,
            )
        }
    }
}
fn inspect(blob: Vec<u8>) -> Result<Option<Candidate>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(&blob)).map_err(|_| "ZIP 格式错误。")?;
    if zip.index_for_name("plugin.yml").is_none() {
        return Ok(None);
    }
    if zip.len() > 64 {
        return Err("插件文件过多。");
    }
    let mut files = BTreeMap::new();
    let mut names = BTreeSet::new();
    let mut manifest = None;
    let mut left = 128 * 1024 * 1024;
    for i in 0..zip.len() {
        let f = zip.by_index(i).map_err(|_| "损坏的 ZIP。")?;
        let name = f.name().to_owned();
        if !f.is_file()
            || f.is_symlink()
            || !simple(&name)
            || !names.insert(name.to_ascii_lowercase())
        {
            return Err("ZIP 需使用不重名的平铺文件。");
        }
        let bytes = capped(
            f,
            if name == "plugin.yml" {
                left.min(65536)
            } else {
                left
            },
        )?;
        left -= bytes.len() as u64;
        if name == "plugin.yml" {
            manifest =
                Some(serde_yaml_ng::from_slice::<Manifest>(&bytes).map_err(|_| "应用清单无效。")?);
        }
        files.insert(name, format!("{:x}", Sha256::digest(&bytes)));
    }
    drop(zip);
    let m = manifest.ok_or("没有 plugin.yml。")?;
    if m.platform != std::env::consts::OS {
        return Ok(None);
    }
    if !valid_id(&m.id)
        || m.mode != "resident"
        || m.abi != 1
        || !m.entry.ends_with(".dll")
        || !files.contains_key(&m.entry)
        || semver::Version::parse(&m.version).is_err()
    {
        return Err("插件 ID、入口、版本或 ABI 无效。");
    }
    Ok(Some(Candidate {
        package: Package::Ordinary(blob),
        release: Release {
            id: m.id,
            version: m.version,
            platform: m.platform,
            files,
        },
    }))
}
pub(super) fn choices(source: &str) -> Result<Option<Vec<super::Choice>>> {
    let store = Storage::open(source, None)?;
    let assets = assets(&store)?;
    if assets.iter().any(|a| a.name == "index.json") {
        return Ok(None);
    }
    let mut out = Vec::new();
    for a in assets
        .into_iter()
        .filter(|a| a.name.to_ascii_lowercase().ends_with(".zip") && simple(&a.name))
    {
        let hash = match &store {
            Storage::Github(..) => a
                .digest
                .and_then(|d| d.strip_prefix("sha256:").map(str::to_owned)),
            Storage::Local(_) => Some(format!(
                "{:x}",
                Sha256::digest(store.read(&a.name, 129 * 1024 * 1024)?)
            )),
        };
        if let Some(hash) = hash.filter(|s| super::key(s).is_ok()) {
            out.push(super::Choice {
                label: a.name,
                hash,
                ordinary: true,
            });
        }
    }
    if out.is_empty() {
        return Err("没有带 SHA-256 的可安装 ZIP。");
    }
    if out.len() > 64 {
        return Err("发布附件过多。");
    }
    Ok(Some(out))
}
pub(super) fn download(source: &str, choice: &super::Choice) -> Result<Option<Candidate>> {
    let blob = Storage::open(source, None)?.read(&choice.label, 129 * 1024 * 1024)?;
    if !choice
        .hash
        .eq_ignore_ascii_case(&format!("{:x}", Sha256::digest(&blob)))
    {
        return Err("ZIP 的 SHA-256 不符，请重新读取仓库。");
    }
    inspect(blob)
}
pub(super) fn find(source: &str, id: &str) -> Result<Candidate> {
    let mut selected = None;
    let mut total = 0;
    for choice in choices(source)?.ok_or("发布源已变化，请重新读取。")? {
        if crate::service::STOP.load(std::sync::atomic::Ordering::Acquire) {
            return Err("已停止。");
        }
        if let Some(pkg) = download(source, &choice)? {
            if let Package::Ordinary(blob) = &pkg.package {
                total += blob.len();
            }
            if total > 256 * 1024 * 1024 {
                return Err("本次检查的包过大。");
            }
            if pkg.release.id == id && selected.replace(pkg).is_some() {
                return Err("多个附件声明了同一插件 ID。");
            }
        }
    }
    selected.ok_or("发布中没有该插件。")
}
