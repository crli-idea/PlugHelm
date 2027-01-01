use anyhow::{Context, Result, ensure};
use plughelm_tree::{Node, component};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub const CORE: &str = "@core";
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Install,
    Update,
    Remove,
}
#[derive(Clone, Debug)]
pub struct Row {
    pub key: String,
    pub name: String,
    pub version: String,
    pub status: String,
    pub selectable: bool,
    pub changed: bool,
}
#[derive(Serialize, Deserialize)]
pub struct Change {
    pub key: String,
    pub path: PathBuf,
    pub node: Option<Node>,
}

/// Return a subtree's installed location, also used for non-executable groups.
pub fn paths(doc: &Node) -> Result<BTreeMap<String, PathBuf>> {
    doc.paths().map_err(anyhow::Error::msg)
}

/// Return all program nodes within the selected install unit, without matching similar prefixes.
pub fn covers(parent: &str, id: &str) -> bool {
    id == parent || id.strip_prefix(parent).is_some_and(|s| s.starts_with('.'))
}

/// Only a placeholder left by a child installation may be promoted to a full bundle.
fn partial_group(node: &Node) -> bool {
    node.fields
        .get("partial")
        .and_then(|v| v.as_bool())
        .unwrap_or_default()
}

/// Project the tree for the UI; presence of an asset, not a folder, controls independent selection.
pub fn rows(local: &Node, remote: &Node, add: bool, root: &Path) -> Result<Vec<Row>> {
    let mut result = vec![];
    if !add && let Some(core) = local.fields.get("core") {
        let old = core["version"].as_str().unwrap_or_default();
        let new = remote
            .fields
            .get("core")
            .and_then(|v| v["version"].as_str())
            .unwrap_or("");
        result.push(Row {
            key: CORE.into(),
            name: "Core".into(),
            version: old.into(),
            status: new.into(),
            selectable: !new.is_empty(),
            changed: !new.is_empty() && old != new,
        });
    }
    let tree = if add { remote } else { local };
    for (key, path) in paths(tree)? {
        let n = tree.find(&key).unwrap();
        let old = local.find(&key);
        let new = remote.find(&key);
        let asset = !n.text("asset").is_empty()
            && n.supports(std::env::consts::OS, std::env::consts::ARCH, 1);
        let partial = old.is_some_and(partial_group);
        let missing = !add
            && (!root.join(&path).is_dir()
                || (!n.text("entry").is_empty()
                    && !root.join(&path).join(n.text("entry")).is_file()));
        let changed = asset
            && new.is_some_and(|r| {
                !r.text("asset").is_empty() && (missing || r.version != n.version)
            });
        let status = if add && partial && asset {
            "可补装整组"
        } else if add && old.is_some() {
            "已安装"
        } else if !asset {
            "随组管理"
        } else if add {
            "可安装"
        } else if missing {
            "缺少程序"
        } else if changed {
            &new.unwrap().version
        } else if new.is_some() {
            "最新"
        } else if remote.children.is_empty() {
            "未检查"
        } else {
            "来源未提供"
        };
        result.push(Row {
            key,
            name: n.name.clone(),
            version: n.version.clone(),
            status: status.into(),
            selectable: asset && (!add || old.is_none() || partial),
            changed,
        });
    }
    Ok(result)
}

/// Insert missing ancestors as descriptions only; never pull in unselected siblings.
fn merge(dst: &mut Node, src: &Node, key: &str, value: Option<Node>) -> Result<()> {
    let (id, rest) = key.split_once('.').unwrap_or((key, ""));
    let index = dst.children.iter().position(|c| c.id == id);
    if rest.is_empty() {
        if let Some(i) = index {
            dst.children.remove(i);
        }
        if let Some(v) = value {
            dst.children.insert(index.unwrap_or(dst.children.len()), v)
        }
        return Ok(());
    }
    let child = src.find(id).context("缺少父节点")?;
    let i = index.unwrap_or_else(|| {
        let mut parent = child.clone();
        parent.children.clear();
        parent.fields.insert("partial".into(), true.into());
        for f in ["entry", "asset", "sha256"] {
            parent.fields.remove(f);
        }
        dst.children.push(parent);
        dst.children.len() - 1
    });
    merge(&mut dst.children[i], child, rest, value)?;
    if dst.children[i].children.is_empty() && dst.children[i].text("entry").is_empty() {
        dst.children.remove(i);
    }
    Ok(())
}

/// Only an existing Core from the same repository can replace its declared executable set.
fn core_change(next: &mut Node, remote: &Node) -> Result<Change> {
    let source = remote.fields.get("core").context("缺少核心包")?;
    let current = next.fields.get("core").context("未安装核心")?;
    ensure!(
        source["id"] == current["id"]
            && source["files"] == current["files"]
            && crate::repository::source(source["source"].as_str().unwrap_or_default())?
                == crate::repository::source(current["source"].as_str().unwrap_or_default())?,
        "核心不匹配"
    );
    next.fields.insert("core".into(), source.clone());
    Ok(Change {
        key: CORE.into(),
        path: PathBuf::new(),
        node: Some(serde_json::from_value(source.clone())?),
    })
}

/// Existing node locations belong to the user; remember the archive layout separately.
fn retain_paths(node: &mut Node, old: &Node) {
    node.path = old.path.clone();
    for child in &mut node.children {
        if let Some(prev) = old.find(&child.id) {
            retain_paths(child, prev);
        }
    }
}

/// Deduplicate covered operations. Parent replacement follows the publisher, including lower child versions.
pub fn plan(
    local: &Node,
    remote: &Node,
    mut keys: Vec<String>,
    mode: Mode,
    folder: &str,
) -> Result<(Node, Vec<Change>)> {
    ensure!(!keys.is_empty(), "请先勾选插件");
    ensure!(
        folder.is_empty() || (mode == Mode::Install && keys.len() == 1 && component(folder)),
        "只可为单个选中节点指定目录名"
    );
    let old = paths(local)?;
    if mode != Mode::Remove {
        paths(remote)?;
    }
    let mut next = local.clone();
    let mut changes: Vec<Change> = vec![];
    keys.sort();
    for key in keys {
        if changes.iter().any(|c| covers(&c.key, &key)) {
            continue;
        }
        if key == CORE {
            ensure!(mode == Mode::Update, "不能安装或卸载核心");
            changes.push(core_change(&mut next, remote)?);
            continue;
        }
        let previous = local.find(&key);
        ensure!(
            mode == Mode::Install || previous.is_some_and(|n| !n.text("asset").is_empty()),
            "没有独立安装包"
        );
        ensure!(
            mode != Mode::Install || previous.is_none_or(partial_group),
            "目标已安装"
        );
        let node = if mode == Mode::Remove {
            None
        } else {
            let mut item = remote.find(&key).context("远程没有该节点")?.clone();
            ensure!(
                item.supports(std::env::consts::OS, std::env::consts::ARCH, 1),
                "插件不支持当前平台或架构"
            );
            ensure!(!item.text("asset").is_empty(), "仅能随父组安装");
            if let Some(prev) = previous {
                ensure!(folder.is_empty(), "补装组时保留已有目录");
                retain_paths(&mut item, prev);
            } else if !folder.is_empty() {
                item.path = folder.into()
            }
            Some(item)
        };
        merge(
            &mut next,
            if mode == Mode::Remove { local } else { remote },
            &key,
            node,
        )?;
        let path = if mode == Mode::Remove {
            old[&key].clone()
        } else {
            paths(&next)?[&key].clone()
        };
        let node = if mode == Mode::Remove {
            None
        } else {
            remote.find(&key).cloned()
        };
        changes.push(Change { key, path, node });
    }
    Ok((next, changes))
}
