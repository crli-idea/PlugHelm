//! Record only successful moves. The caller decides when the module is safe to restore.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::PathBuf};

#[derive(Serialize, Deserialize)]
pub(crate) struct SessionInfo {
    pub manager: u32,
    pub runtime: u32,
    pub standalone: bool,
    pub lease: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Plan {
    pub session: SessionInfo,
    pub home: PathBuf,
    pub updater: String,
    pub ready: BTreeMap<String, String>,
    pub core: BTreeMap<String, String>,
    pub app: BTreeMap<String, String>,
}

pub struct Target {
    pub dest: PathBuf,
    pub new: Option<PathBuf>,
    pub old: PathBuf,
}

/// 目标未占用时移动文件，成功后返回可供回滚的反向路径。
fn move_to(from: PathBuf, to: PathBuf) -> io::Result<(PathBuf, PathBuf)> {
    if to.try_exists()? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(&from, &to)?;
    Ok((to, from))
}

#[derive(Default)]
pub struct Transaction(Vec<(PathBuf, PathBuf)>);
impl Transaction {
    /// 先备份原目标，再放入暂存内容；没有新内容时只移出原目标。
    pub fn apply(&mut self, target: Target) -> io::Result<()> {
        let Target { dest, old, new } = target;
        if dest.try_exists()? {
            self.0.push(move_to(dest.clone(), old)?);
        }
        if let Some(new) = new {
            self.0.push(move_to(new, dest)?);
        }
        Ok(())
    }

    /// 逆序撤销已成功的移动；遇到目标被占用时停止，避免覆盖其他文件。
    pub fn rollback(self) -> io::Result<()> {
        for (from, to) in self.0.into_iter().rev() {
            move_to(from, to)?;
        }
        Ok(())
    }
}
