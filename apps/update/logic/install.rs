//! Ordinary installs only move app/. Configuration and data stay with the original group.
use crate::Result;
use crate::transaction::{Target, Transaction};
use crate::{
    catalog::Installed,
    remote::{self, Candidate},
};
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize, Default)]
struct Config {
    temp: Option<PathBuf>,
}

pub(crate) struct Storage {
    pub home: PathBuf,
    pub temp: PathBuf,
    plugins: PathBuf,
}
impl Storage {
    /// 定位插件根目录和私有工作目录，解析临时目录配置。
    pub fn open(data: &Path) -> Result<Self> {
        let home = data.parent().ok_or("无效目录")?;
        let config = match fs::read(home.join("config.yml")) {
            Ok(bytes) => serde_yaml_ng::from_slice::<Config>(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(e) => return Err(e.into()),
        };
        let temp = home.join(config.temp.unwrap_or_else(|| "temp".into()));
        fs::create_dir_all(&temp)?;
        let plugins = std::env::current_exe()?
            .parent()
            .ok_or("无效目录")?
            .join("plugins")
            .canonicalize()?;
        Ok(Self {
            plugins,
            home: home.to_owned(),
            temp: temp.canonicalize()?,
        })
    }

    /// 取得插件目录的上一级安装根目录。
    pub fn root(&self) -> Result<&Path> {
        self.plugins.parent().ok_or_else(|| "无效目录".into())
    }

    /// 读取上次跨进程更新的结果，供界面显示。
    pub(super) fn last_update(&self) -> &'static str {
        let status = fs::read_to_string(self.temp.join("update-state")).unwrap_or_default();
        match status.as_str() {
            "committed" => "上次系统更新成功。",
            "rolled_back" => "上次系统更新未成功，已恢复原文件。",
            "" => "",
            _ => "上次更新中断，请检查临时目录中的 update-state 和备份。",
        }
    }

    // LIST supplies each directory component. Never guess the folder from the ID.
    /// 根据已安装项的分组和目录信息还原其位置。
    pub fn location(&self, item: &Installed) -> Result<PathBuf> {
        let mut path = self.plugins.clone();
        for part in item.groups.iter().map(|(dir, _)| dir).chain([&item.folder]) {
            if Path::new(part).file_name() != Some(part.as_ref()) {
                return Err("缺少插件目录或目录名无效，请检查运行器版本".into());
            }
            path.push(part);
        }
        path.push("app");
        let file = path.join("plugin.yml");
        if file.canonicalize()? != file || file.metadata()?.len() > 65536 {
            return Err("插件路径或清单无效".into());
        }
        let spec: serde_yaml_ng::Value = serde_yaml_ng::from_slice(&fs::read(file)?)?;
        if spec["id"] != item.id || spec["version"] != item.version {
            return Err("清单已变化，请刷新".into());
        }
        Ok(path)
    }

    /// 为本次操作创建独立工作目录。
    pub fn work(&self) -> Result<PathBuf> {
        use std::time::{SystemTime, UNIX_EPOCH};
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let work = self
            .temp
            .join(format!("job-{}-{stamp}", std::process::id()));
        fs::create_dir(&work)?;
        Ok(work)
    }

    // Keep the portable relative path in our own data, never in another App's config.
    /// 记录卸载前的位置，以便重装时保留嵌套分组。
    pub fn remember(&self, app: &Installed, dest: &Path) -> Result<()> {
        let dir = self.home.join("data/locations");
        fs::create_dir_all(&dir)?;
        let relative = dest
            .parent()
            .and_then(|p| p.strip_prefix(&self.plugins).ok())
            .ok_or("目录不明")?;
        let record = serde_json::to_vec(&(relative, app.source()))?;
        Ok(fs::write(dir.join(&app.id), record)?)
    }

    /// 优先使用有效的历史安装位置，否则按候选包确定目标目录。
    pub fn destination(&self, c: &Candidate) -> Result<PathBuf> {
        let record = self.home.join("data/locations").join(&c.info.id);
        let mut home = self.plugins.clone();
        if record.try_exists()? {
            let (relative, source): (PathBuf, Option<String>) =
                serde_json::from_slice(&fs::read(record)?)?;
            if let Some(s) = source
                && !remote::repo(&s)?.eq_ignore_ascii_case(&c.repo)
            {
                return Err("保留配置来自其他仓库".into());
            }
            for part in relative.components() {
                let std::path::Component::Normal(name) = part else {
                    return Err("无效的安装路径".into());
                };
                if home != self.plugins
                    && (!home.join("group.yml").is_file() || home.join("app").exists())
                {
                    return Err("原分组已改变".into());
                }
                home.push(name);
                if home.canonicalize()? != home {
                    return Err("原目录已改变".into());
                }
            }
        } else {
            home.push(&c.info.id);
            fs::create_dir_all(&home)?;
        }
        if home == self.plugins
            || home.canonicalize()? != home
            || home.join("group.yml").exists()
            || home.join("app").symlink_metadata().is_ok()
        {
            return Err("安装位置已被占用".into());
        }
        Ok(home.join("app"))
    }
}

/// 替换目标再尝试启动；失败时撤销文件变更，原来有实例则尝试恢复运行。
pub fn activate(target: Target, old: bool, mut start: impl FnMut() -> Result<()>) -> Result<()> {
    let mut tx = Transaction::default();
    let enable = target.new.is_some();
    let result = tx
        .apply(target)
        .map_err(crate::Error::from)
        .and_then(|_| if enable { start() } else { Ok(()) });
    if let Err(reason) = result {
        tx.rollback()?;
        if old {
            start().map_err(|e| format!("已恢复文件，重启失败：{e}"))?;
        }
        return Err(format!("已回滚：{reason}").into());
    }
    Ok(())
}

#[cfg(test)]
#[path = "../test/rollback.rs"]
mod tests;
