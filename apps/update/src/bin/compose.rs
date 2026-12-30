//! One-shot builder for a new portable directory. Never edits an existing platform.
use plughelm_update::{
    settings::Source,
    source::{Candidate, simple},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Feed {
    repository: String,
    tag: String,
    public_key: String,
}
#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Member {
    id: String,
    version: String,
    source: String,
    path: String,
    grant: Option<BTreeMap<String, Value>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Collection {
    name: String,
    sources: BTreeMap<String, Feed>,
    apps: Vec<Member>,
}

fn check_component(s: &str) -> Result<()> {
    if s.is_empty()
        || s.starts_with('.')
        || s.ends_with(['.', ' '])
        || s.len() > 100
        || !s.chars().all(|c| c.is_alphanumeric() || "._- ".contains(c))
    {
        return Err(format!("无效目录名：{s}").into());
    }
    Ok(())
}

fn assemble(plan: Collection, root: &Path, base: &Path) -> Result<()> {
    let runtime: BTreeMap<String, String> =
        serde_json::from_slice(&fs::read(base.join("bootstrap.json"))?)?;
    for (name, hash) in runtime {
        if !simple(&name) {
            return Err("无效引导文件".into());
        }
        let bytes = fs::read(base.join(&name))?;
        if format!("{:x}", Sha256::digest(&bytes)) != hash {
            return Err(format!("基础文件不匹配：{name}").into());
        }
        fs::write(root.join(name), bytes)?;
    }
    let data = root.join("work");
    let plugins = root.join("plugins");
    fs::create_dir(&plugins)?;
    let mut enabled = BTreeMap::new();
    let mut members = BTreeMap::new();
    let mut paths = BTreeSet::new();
    for m in &plan.apps {
        if let Some(old) = members.insert(&m.id, m) {
            if m != old {
                return Err(format!("应用版本、路径或授权冲突：{}", m.id).into());
            }
            continue;
        }
        if !paths.insert(m.path.to_lowercase()) || m.path.split('/').count() > 17 {
            return Err(format!("目录冲突或层级过深：{}", m.path).into());
        }
        for segment in m.path.split('/') {
            check_component(segment)?
        }
    }
    for m in members.values() {
        let mut dir = plugins.clone();
        let mut segments = m.path.split('/').peekable();
        while let Some(part) = segments.next() {
            dir.push(part);
            if segments.peek().is_some() {
                if dir.join("app").exists() {
                    return Err("应用目录不能同时作为分组".into());
                }
                fs::create_dir_all(&dir)?;
                fs::write(
                    dir.join("group.yml"),
                    serde_yaml_ng::to_string(&json!({"name":part}))?,
                )?;
            } else {
                fs::create_dir(&dir)?;
            }
        }
        let feed = plan.sources.get(&m.source).ok_or("未知来源")?;
        let cfg = Source {
            source: format!("github:{}", feed.repository),
            public_key: feed.public_key.clone(),
            ..Default::default()
        };
        println!("{} {} -> {}", m.id, m.version, m.path);
        let package = Candidate::fetch_at(&m.id, &cfg, Some(&feed.tag))?;
        if package.release.version != m.version {
            return Err(format!("版本不匹配：{}", m.id).into());
        }
        package.stage(&data, &AtomicBool::new(false))?;
        let app = dir.join("app");
        fs::rename(data.join("outbox").join(&m.id), &app)?;
        if let Some(mut grant) = m.grant.clone() {
            let manifest: Value = serde_yaml_ng::from_slice(&fs::read(app.join("plugin.yml"))?)?;
            if grant
                .keys()
                .any(|k| !matches!(k.as_str(), "access" | "calls" | "bindings" | "targets"))
            {
                return Err("权限字段无效，不能直接指定摘要或修订".into());
            }
            let files = &package.release.files;
            grant.insert("manifest".into(), json!(files["plugin.yml"]));
            grant.insert(
                "module".into(),
                json!(files[manifest["entry"].as_str().ok_or("缺少入口")?]),
            );
            enabled.insert(&m.id, grant);
        }
    }
    if members.is_empty() {
        return Err("组合不能为空".into());
    }
    fs::remove_dir(data.join("outbox"))?;
    fs::remove_dir(data)?;
    fs::write(
        root.join("config.example.yml"),
        serde_yaml_ng::to_string(&json!({"enabled":enabled}))?,
    )?;
    Ok(())
}

fn run() -> Result<()> {
    let file = PathBuf::from(
        env::args_os()
            .nth(1)
            .ok_or("请将可信组合 YAML 拖到 compose.exe 上")?,
    )
    .canonicalize()?;
    let plan: Collection = serde_yaml_ng::from_slice(&fs::read(&file)?)?;
    check_component(&plan.name)?;
    let parent = file.parent().ok_or("无效的组合路径")?;
    let dest = parent.join(&plan.name);
    if dest.try_exists()? {
        return Err(format!("目录已存在，不覆盖：{}", dest.display()).into());
    }
    let temp = parent.join(format!(".assemble-{}", std::process::id()));
    let exe = env::current_exe()?;
    fs::create_dir(&temp)?;
    let result = assemble(plan, &temp, exe.parent().ok_or("缺少基础目录")?).and_then(|()| {
        fs::rename(&temp, &dest)?;
        Ok(())
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(&temp);
    }
    result?;
    println!(
        "已生成 {}，请核对 config.example.yml 后使用 Start.cmd",
        dest.display()
    );
    Ok(())
}

fn main() -> std::process::ExitCode {
    let result = run();
    if let Err(e) = &result {
        eprintln!("组装失败：{e}")
    }
    if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        println!("按 Enter 关闭");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    if result.is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}
