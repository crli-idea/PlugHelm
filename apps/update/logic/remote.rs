use crate::Result;
use reqwest::{Client, StatusCode};
use semver::Version;
use serde::Deserialize;
use std::{collections::BTreeMap, time::Duration};
use tokio::sync::watch;

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Release {
    pub id: String,
    pub version: Version,
    pub platform: String,
    abi: Option<u32>,
    pub files: BTreeMap<String, String>,
    asset: Option<String>,
    arch: Option<String>,
}
impl Release {
    /// 根据发行文件清单识别 Core 包。
    pub fn core(&self) -> bool {
        self.files.contains_key("core.json")
    }
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub info: Release,
    pub repo: String,
    pub base: String,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
}
#[derive(Deserialize)]
struct Tag {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Item {
    manifest: String,
}

/// 从支持的仓库地址提取并校验所有者与仓库名。
pub fn repo(source: &str) -> Result<&str> {
    let raw = source.trim().trim_end_matches('/');
    let name = raw
        .strip_prefix("github:")
        .or_else(|| raw.strip_prefix("https://github.com/"))
        .unwrap_or(raw)
        .trim_end_matches(".git");
    if let Some((org, project)) = name.split_once('/')
        && safe(org)
        && safe(project)
    {
        return Ok(name);
    }
    Err("请输入 GitHub 仓库链接或 owner/repo".into())
}

/// 检查发行标识能否安全用作单个路径组件。
pub fn safe(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && !s.ends_with('.')
        && s.len() <= 160
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
}

/// 解析发行索引并按来源、版本通道和包信息筛选候选项。
fn parse_index(raw: &[u8], repo: &str, base: &str, preview: bool) -> Result<Vec<Candidate>> {
    let mut found = Vec::new();
    let index: BTreeMap<String, Item> = serde_json::from_slice(raw)?;
    for (id, item) in index {
        let info: Release = serde_json::from_str(&item.manifest)?;
        if id != info.id
            || !safe(&id)
            || !id.contains('.')
            || info.platform != std::env::consts::OS
            || info
                .arch
                .as_deref()
                .is_some_and(|a| a != std::env::consts::ARCH)
            || info.abi.is_some_and(|a| a != 1)
            || (!preview && !info.version.pre.is_empty())
        {
            continue;
        }
        found.push(Candidate {
            info,
            repo: repo.into(),
            base: base.to_owned(),
        })
    }
    Ok(found)
}

// A worker owns the client and its event loop for one operation. No resident pool.
struct Feed {
    client: Client,
    runtime: tokio::runtime::Runtime,
    stop: watch::Receiver<bool>,
}

impl Feed {
    /// 为当前工作任务创建 HTTP 客户端和事件循环，并订阅取消信号。
    fn new(stop: &watch::Receiver<bool>) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let client = Client::builder().user_agent("PlugHelm-update").build()?;
        Ok(Self {
            client,
            runtime,
            stop: stop.clone(),
        })
    }

    // Race cancellation against both the headers and the bounded body read.
    /// 在超时、响应大小和取消约束下读取响应，允许调用方指定可跳过的状态。
    fn fetch(
        &self,
        url: &str,
        seconds: u64,
        limit: usize,
        fallback: &[StatusCode],
    ) -> Result<Option<Vec<u8>>> {
        let mut stop = self.stop.clone();
        if *stop.borrow() {
            return Err("操作已取消".into());
        }
        let read = async {
            let response = self
                .client
                .get(url)
                .timeout(Duration::from_secs(seconds))
                .send()
                .await?;
            if fallback.contains(&response.status()) {
                return Ok(None);
            }
            let mut response = response.error_for_status()?;
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                if chunk.len() > limit - bytes.len() {
                    return Err("文件过大".into());
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(Some(bytes))
        };
        self.runtime.block_on(async {
            tokio::select! {
                biased;
                _ = stop.changed() => Err("操作已取消".into()),
                result = read => result,
            }
        })
    }

    /// 获取必需资源，缺失时返回错误。
    fn get(&self, url: &str, seconds: u64, limit: usize) -> Result<Vec<u8>> {
        self.fetch(url, seconds, limit, &[])?
            .ok_or_else(|| "缺少响应".into())
    }

    /// 从发行 API 获取符合通道要求的标签。
    fn tags(&self, repo: &str, preview: bool) -> Result<Vec<String>> {
        let url = format!("https://api.github.com/repos/{repo}/releases?per_page=20");
        let fallback = [StatusCode::FORBIDDEN, StatusCode::TOO_MANY_REQUESTS];
        if let Some(raw) = self.fetch(&url, 4, 8 << 20, &fallback)? {
            let tags: Vec<Tag> = serde_json::from_slice(&raw)?;
            return Ok(tags
                .into_iter()
                .filter(|t| {
                    !t.draft
                        && (preview || !t.prerelease)
                        && safe(&t.tag_name)
                        && t.assets.iter().any(|a| a.name == "index.json")
                })
                .map(|t| t.tag_name)
                .collect());
        }
        self.page_tags(repo, preview)
    }

    /// 在 API 配额受限时从仓库发行页面提取可用标签。
    fn page_tags(&self, repo: &str, preview: bool) -> Result<Vec<String>> {
        // Anonymous API quota exhausted: only follow the repository's own release fragments.
        let html = self.get(&format!("https://github.com/{repo}/releases"), 4, 4 << 20)?;
        let page = String::from_utf8_lossy(&html);
        let prefix = format!("src=\"https://github.com/{repo}/releases/expanded_assets/");
        if !page.contains(&prefix) {
            return Err("GitHub API 限流，无法读取发布列表".into());
        }
        let mut found = Vec::new();
        for block in page.split("<section") {
            let Some((head, tail)) = block.split_once(&prefix) else {
                continue;
            };
            let tag = tail.split('"').next().unwrap_or_default();
            if !safe(tag) || (!preview && head.contains(">Pre-release<")) {
                continue;
            }
            let fragment = self.get(
                &format!("https://github.com/{repo}/releases/expanded_assets/{tag}"),
                4,
                2 << 20,
            )?;
            if String::from_utf8_lossy(&fragment).contains(&format!(
                "href=\"/{repo}/releases/download/{tag}/index.json\""
            )) {
                found.push(tag.to_string())
            }
        }
        Ok(found)
    }

    /// 按发行标签收集历史版本的候选包。
    fn history(&self, repo: &str, preview: bool) -> Result<Vec<Candidate>> {
        let mut found = Vec::new();
        for tag in self.tags(repo, preview)? {
            let base = format!("https://github.com/{repo}/releases/download/{tag}");
            let raw = self.get(&format!("{base}/index.json"), 4, 1 << 20)?;
            found.extend(parse_index(&raw, repo, &base, preview)?);
        }
        found.sort_by(|a, b| {
            a.info
                .id
                .cmp(&b.info.id)
                .then_with(|| b.info.version.cmp(&a.info.version))
        });
        found.dedup_by(|a, b| a.info.id == b.info.id && a.info.version == b.info.version);
        Ok(found)
    }
}
pub(crate) struct Source {
    pub stop: watch::Receiver<bool>,
}
impl Source {
    // Stable checks need a single index, not the assets of every past release.
    // Keep the release digest with the selection so a moving latest URL cannot change it.
    /// 按查询范围取得远端候选项，区分最新发行和历史版本。
    pub fn catalog(
        &self,
        source: &str,
        preview: bool,
        installed: Option<&[&str]>,
    ) -> Result<Vec<Candidate>> {
        let repo = repo(source)?;
        #[cfg(feature = "local-fixture")]
        if let Some(dir) = std::env::var_os("FIXTURE_FEED") {
            let raw = std::fs::read(std::path::Path::new(&dir).join("index.json"))?;
            return parse_index(&raw, repo, "fixture", preview);
        }
        let feed = Feed::new(&self.stop)?;
        if let Some(ids) = installed
            && !preview
        {
            let base = format!("https://github.com/{repo}/releases/latest/download");
            let url = format!("{base}/index.json");
            if let Some(raw) = feed.fetch(&url, 4, 1 << 20, &[StatusCode::NOT_FOUND])? {
                let latest = parse_index(&raw, repo, &base, false)?;
                if ids.iter().all(|id| latest.iter().any(|c| c.info.id == *id)) {
                    return Ok(latest);
                }
            }
        }
        feed.history(repo, preview)
    }

    /// 校验 ZIP 文件名，在大小和时间限制内下载选中的发行资产。
    pub fn download(&self, c: &Candidate) -> Result<Vec<u8>> {
        let asset = c
            .info
            .asset
            .clone()
            .unwrap_or_else(|| format!("{}.zip", c.info.id));
        if !safe(&asset) || !asset.ends_with(".zip") {
            return Err("发行文件名无效".into());
        }
        #[cfg(feature = "local-fixture")]
        if c.base == "fixture" {
            let feed = std::env::var_os("FIXTURE_FEED").ok_or("missing fixture")?;
            let data = std::fs::read(std::path::Path::new(&feed).join(asset))?;
            return Ok(data);
        }
        let url = format!("{}/{asset}", c.base);
        Feed::new(&self.stop)?.get(&url, 60, 64 << 20)
    }
}

#[cfg(test)]
#[path = "../test/cancel.rs"]
mod tests;
