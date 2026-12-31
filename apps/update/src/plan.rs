use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct UpdatePlan {
    #[serde(default)] pub root: PathBuf,
    #[serde(default)] pub temp: PathBuf,
    #[serde(default)] pub manager_pid: Option<u32>,
    #[serde(default)] pub runtime_pid: Option<u32>,
    #[serde(default)] pub restart: Option<PathBuf>,
    #[serde(default)] pub force: bool,
    #[serde(default = "default_timeout")] pub timeout_seconds: u64,
    pub targets: Vec<Target>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Target {
    pub destination: PathBuf,
    pub staged: PathBuf,
    pub backup: PathBuf,
}

fn default_timeout() -> u64 { 10 }

impl UpdatePlan {
    pub fn read(path: &std::path::Path) -> Result<Self, &'static str> {
        let bytes = fs::read(path).map_err(|_| "update_plan_missing")?;
        serde_json::from_slice(&bytes).map_err(|_| "update_plan_invalid")
    }

    pub fn journal(&self, phase: &str) -> Result<(), &'static str> {
        fs::create_dir_all(&self.temp).map_err(|_| "update_io")?;
        fs::write(self.temp.join("update-state"), phase).map_err(|_| "update_io")
    }
}
