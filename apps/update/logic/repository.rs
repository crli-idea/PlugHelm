use anyhow::{Context, Result, ensure};
use plughelm_tree::{Node, component};
use reqwest::blocking::Client;
use std::{collections::BTreeMap, io::Read, time::Duration};

/// Normalize GitHub links before deduplication. Accept only a repository, never a supplied download URL.
pub fn source(input: &str) -> Result<String> {
    let repo = input
        .trim()
        .trim_end_matches('/')
        .trim_start_matches("https://github.com/")
        .trim_start_matches("github:")
        .trim_end_matches(".git");
    ensure!(
        repo.split('/').count() == 2
            && repo.split('/').all(|p| component(p)
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))),
        "请输入 GitHub 仓库地址"
    );
    Ok(repo.to_ascii_lowercase())
}

/// The assets attached to one GitHub Release. URLs come from the Release API, never from a guessed path.
#[derive(Clone, Default)]
pub struct Release {
    pub assets: BTreeMap<String, String>,
}

/// Read the latest GitHub Release asset list without inspecting source files or release history.
fn latest(repo: &str) -> Result<Release> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let bytes = Client::builder()
        .timeout(Duration::from_secs(15))
        .build()?
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "PlugHelm-Updater")
        .send()?
        .error_for_status()?
        .bytes()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes)?;
    let assets = value["assets"]
        .as_array()
        .context("latest Release has no asset list")?
        .iter()
        .map(|asset| {
            let name = asset["name"]
                .as_str()
                .context("Release asset has no name")?;
            let url = asset["browser_download_url"]
                .as_str()
                .context("Release asset has no download URL")?;
            ensure!(component(name) && !url.is_empty(), "invalid Release asset");
            Ok((name.to_owned(), url.to_owned()))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    ensure!(!assets.is_empty(), "latest Release has no assets");
    Ok(Release { assets })
}

/// Bound downloads even when the server does not declare a size.
pub fn fetch(url: &str, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    Client::builder()
        .timeout(Duration::from_secs(35))
        .build()?
        .get(url)
        .send()?
        .error_for_status()?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "下载超出限制");
    Ok(bytes)
}

#[derive(Default)]
pub struct Catalog {
    pub releases: BTreeMap<String, Release>,
    documents: BTreeMap<String, Node>,
}
impl Catalog {
    /// Load one repository's latest Release once for the current catalog lookup.
    fn ensure_release(&mut self, repo: &str) -> Result<()> {
        if !self.releases.contains_key(repo) {
            self.releases.insert(repo.to_owned(), latest(repo)?);
        }
        Ok(())
    }

    /// Resolve independent origins concurrently in small batches, keeping the tag fixed per repository.
    pub fn load(&mut self, repos: &[String]) -> Result<Node> {
        for batch in repos.chunks(4) {
            std::thread::scope(|s| -> Result<()> {
                let workers: Vec<_> = batch
                    .iter()
                    .filter(|r| !self.releases.contains_key(*r))
                    .map(|r| (r, s.spawn(move || latest(r))))
                    .collect();
                for (repo, worker) in workers {
                    self.releases.insert(
                        repo.clone(),
                        worker.join().map_err(|_| anyhow::anyhow!("查询中断"))??,
                    );
                }
                Ok(())
            })?;
        }
        let mut tree = Node::default();
        for repo in repos {
            let mut doc = self.read(repo, "plugin.yml")?;
            ensure!(
                doc.text("platform").is_empty() || doc.text("platform") == std::env::consts::OS,
                "系统不匹配"
            );
            ensure!(
                doc.text("arch").is_empty() || doc.text("arch") == std::env::consts::ARCH,
                "架构不匹配"
            );
            if let Some(mut core) = doc.fields.remove("core") {
                core["source"] = repo.clone().into();
                ensure!(
                    tree.fields.insert("core".into(), core).is_none(),
                    "多个核心来源"
                );
            }
            let roots = if doc.id.is_empty() {
                doc.children
            } else {
                vec![doc]
            };
            for mut root in roots {
                self.expand(&mut root, repo, 1, &mut vec![])?;
                tree.children.push(root);
            }
        }
        tree.paths().map_err(anyhow::Error::msg)?;
        Ok(tree)
    }
    /// Cache each document once during a search, never persist unfinished trees.
    fn read(&mut self, repo: &str, file: &str) -> Result<Node> {
        ensure!(
            component(file) && file.ends_with("plugin.yml"),
            "无效清单名"
        );
        self.ensure_release(repo)?;
        let release = self
            .releases
            .get(repo)
            .context("latest Release was not loaded")?;
        let url = release
            .assets
            .get(file)
            .with_context(|| format!("latest Release is missing attachment {file}"))?;
        if let Some(doc) = self.documents.get(url) {
            return Ok(doc.clone());
        }
        let doc: Node = serde_yaml_ng::from_slice(&fetch(url, 4194304)?)?;
        self.documents.insert(url.to_owned(), doc.clone());
        Ok(doc)
    }
    /// Expand references and inline children in one traversal. Never infer removal from a failed lookup.
    fn expand(
        &mut self,
        node: &mut Node,
        parent: &str,
        depth: usize,
        stack: &mut Vec<String>,
    ) -> Result<()> {
        ensure!(depth <= 16, "清单层级过深");
        let origin = if node.text("source").is_empty() {
            parent.into()
        } else {
            source(node.text("source"))?
        };
        if !node.text("manifest").is_empty() {
            let file = node.text("manifest");
            let key = format!("{origin}/{file}");
            ensure!(!stack.contains(&key), "循环引用");
            let mut child = self.read(&origin, file)?;
            if child.id.is_empty() {
                ensure!(child.children.len() == 1, "引用必须指向一个节点");
                child = child.children.remove(0);
            }
            ensure!(
                node.id.is_empty() || node.id == child.id,
                "引用的节点 ID 不匹配"
            );
            if !node.path.is_empty() {
                child.path = node.path.clone()
            }
            stack.push(key);
            self.expand(&mut child, &origin, depth + 1, stack)?;
            stack.pop();
            *node = child;
            return Ok(());
        }
        node.fields.insert("source".into(), origin.clone().into());
        if !node.text("asset").is_empty() {
            ensure!(
                component(node.text("asset"))
                    && node.text("asset").ends_with(".zip")
                    && !node.version.is_empty()
                    && node.text("sha256").len() == 64
                    && node.text("sha256").bytes().all(|b| b.is_ascii_hexdigit()),
                "无效发行包: {}",
                node.name
            );
            self.ensure_release(&origin)?;
            ensure!(
                self.releases
                    .get(&origin)
                    .is_some_and(|release| release.assets.contains_key(node.text("asset"))),
                "latest Release is missing attachment {}",
                node.text("asset")
            );
        }
        ensure!(
            !node.children.is_empty() || !node.text("entry").is_empty(),
            "无程序入口的叶子节点"
        );
        for child in &mut node.children {
            self.expand(child, &origin, depth + 1, stack)?;
        }
        Ok(())
    }
}
