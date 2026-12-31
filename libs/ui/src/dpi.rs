use std::{cell::Cell, fs, io, path::PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    Inherit,
    System,
    Fixed(i32),
}

impl Policy {
    /// 将窗口缩放策略与继承值合并，未指定时交给系统。
    pub fn resolve(self, default: Option<i32>) -> Option<i32> {
        match self {
            Self::Inherit => default.filter(|dpi| (48..=960).contains(dpi)),
            Self::System => None,
            Self::Fixed(dpi) => Some(dpi),
        }
    }
}

/// Private window state. The caller supplies a separate file per window.
pub struct Dpi {
    file: PathBuf,
    mode: Cell<Policy>,
}

impl Dpi {
    /// 从窗口的私有文件读取偏好并保留原始状态。
    pub fn load(file: PathBuf) -> io::Result<Self> {
        let mode = match fs::read_to_string(&file) {
            Ok(text) => match text.trim().parse::<i32>() {
                Ok(-1) => Policy::Inherit,
                Ok(0) => Policy::System,
                Ok(dpi @ 48..=960) => Policy::Fixed(dpi),
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "DPI: -1 / 0 / 48–960",
                    ));
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Policy::Inherit,
            Err(e) => return Err(e),
        };
        Ok(Self {
            file,
            mode: Cell::new(mode),
        })
    }

    /// 返回窗口当前保存的缩放策略。
    pub fn mode(&self) -> Policy {
        self.mode.get()
    }

    /// 保存新策略前复核原始状态，拒绝覆盖并发修改。
    pub fn save(&self, next: Policy) -> io::Result<()> {
        let value = match next {
            Policy::Inherit => -1,
            Policy::System => 0,
            Policy::Fixed(n @ 48..=960) => n,
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        };
        if next == self.mode() {
            return Ok(());
        }
        if let Some(parent) = self.file.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut tmp = self.file.as_os_str().to_owned();
        tmp.push(format!(".{}.pending", std::process::id()));
        let mut out = fs::File::create_new(&tmp)?;
        let result = (|| {
            use io::Write;
            writeln!(out, "{value}")?;
            out.sync_all()?;
            drop(out);
            if Self::load(self.file.clone())?.mode() != self.mode() {
                return Err(io::Error::other("DPI 状态已被修改，请重启后重试。"));
            }
            fs::rename(&tmp, &self.file)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        } else {
            self.mode.set(next);
        }
        result
    }
}
