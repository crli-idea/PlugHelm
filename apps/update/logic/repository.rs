use anyhow::{Context, Result, ensure};
use plughelm_tree::{Node, component};
use reqwest::blocking::Client;
use serde_json::Value;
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

/// Build the official latest-Release asset root for one public GitHub repository.
pub fn asset_root(repo: &str) -> String {
    format!("https://github.com/{repo}/releases/latest/download")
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
    /// Repository to latest-Release download root. Tests may inject a local HTTP root.
    pub releases: BTreeMap<String, String>,
    documents: BTreeMap<String, Node>,
}
impl Catalog {
    /// Select the Core package matching this host from the release manifest.
    fn core_target(mut core: Value) -> Result<Value> {
        let Some(packages) = core.get("packages").and_then(Value::as_object) else {
            return Ok(core);
        };
        let key = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        let package = packages
            .get(&key)
            .cloned()
            .with_context(|| format!("Release has no Core package for {key}"))?;
        let Some(package) = package.as_object() else {
            return Err(anyhow::anyhow!("invalid Core package {key}"));
        };
        let Some(core_map) = core.as_object_mut() else {
            return Err(anyhow::anyhow!("invalid Core manifest"));
        };
        core_map.remove("packages");
        for (name, value) in package {
            core_map.insert(name.clone(), value.clone());
        }
        Ok(core)
    }

    /// Register one repository's fixed latest-Release download root once.
    fn ensure_release(&mut self, repo: &str) {
        self.releases
            .entry(repo.to_owned())
            .or_insert_with(|| asset_root(repo));
    }

    /// Resolve each repository's root manifest without querying GitHub's REST API.
    pub fn load(&mut self, repos: &[String]) -> Result<Node> {
        let mut tree = Node::default();
        for repo in repos {
            self.ensure_release(repo);
            let mut doc = self.read(repo, "plugin.yml")?;
            if let Some(mut core) = doc.fields.remove("core") {
                core = Self::core_target(core)?;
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
        self.ensure_release(repo);
        let base = self
            .releases
            .get(repo)
            .context("latest Release root was not loaded")?;
        let url = format!("{base}/{file}");
        if let Some(doc) = self.documents.get(&url) {
            return Ok(doc.clone());
        }
        let doc: Node = serde_yaml_ng::from_slice(&fetch(&url, 4194304)?)?;
        self.documents.insert(url, doc.clone());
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
            self.ensure_release(&origin);
        }
        if node.fields.contains_key("entry") {
            ensure!(
                !node.text("platform").is_empty() && !node.text("arch").is_empty(),
                "可运行节点必须声明 platform 和 arch"
            );
            if !node.supports(std::env::consts::OS, std::env::consts::ARCH, 1) {
                node.fields.insert("unsupported".into(), true.into());
            }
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

#[cfg(test)]
mod tests {
    use super::Catalog;
    use serde_json::json;

    #[test]
    fn selects_the_current_core_package() {
        let key = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        let selected = Catalog::core_target(json!({
            "id": "plughelm.core",
            "packages": {key.clone(): {"asset": "core.zip", "files": ["plughelm"]}}
        }))
        .unwrap();
        assert_eq!(selected["asset"], "core.zip");
        assert_eq!(selected["files"][0], "plughelm");
        assert!(selected.get("packages").is_none());
    }

    #[test]
    fn rejects_a_release_without_the_current_core_package() {
        let key = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        let other = if key == "linux-x86_64" {
            "windows-x86_64"
        } else {
            "linux-x86_64"
        };
        assert!(Catalog::core_target(json!({"packages": {other: {}}})).is_err());
    }
}
