use crate::plan::{Target, UpdatePlan};
use std::{fs, path::Path, process::Command};

pub fn spawn_helper(plan: &UpdatePlan, plugin_dir: &Path) -> Result<(), &'static str> {
    let helper = plugin_dir.join("app/update-helper.exe");
    let path = plan.temp.join("update-plan.json");
    fs::create_dir_all(&plan.temp).map_err(|_| "update_io")?;
    fs::write(&path, serde_json::to_vec_pretty(plan).map_err(|_| "update_io")?)
        .map_err(|_| "update_io")?;
    Command::new(helper).arg("--plan").arg(path).spawn().map_err(|_| "helper_start")?;
    Ok(())
}

pub fn replace(plan: &UpdatePlan) -> Result<(), &'static str> {
    validate(plan)?;
    wait_process(plan.manager_pid, plan.timeout_seconds, plan.force)?;
    wait_process(plan.runtime_pid, plan.timeout_seconds, plan.force)?;
    plan.journal("stopped")?;
    let mut done: Vec<&Target> = Vec::new();
    for target in &plan.targets {
        if let Err(error) = swap(target) {
            rollback(&done);
            let _ = plan.journal("rollback");
            return Err(error);
        }
        done.push(target);
        plan.journal("replaced")?;
    }
    plan.journal("committed")?;
    for target in &done { let _ = fs::remove_dir_all(&target.backup); }
    if let Some(command) = &plan.restart {
        std::process::Command::new(command).spawn().map_err(|_| "restart_failed")?;
    }
    Ok(())
}

fn validate(plan: &UpdatePlan) -> Result<(), &'static str> {
    if plan.root.as_os_str().is_empty() || plan.temp.as_os_str().is_empty() || plan.targets.is_empty() {
        return Err("update_plan_invalid");
    }
    if !plan.temp.starts_with(&plan.root) { return Err("update_path_invalid"); }
    for target in &plan.targets {
        if !target.destination.starts_with(&plan.root)
            || !target.staged.starts_with(&plan.temp)
            || !target.backup.starts_with(&plan.temp)
            || !target.staged.is_dir()
        { return Err("update_path_invalid"); }
    }
    Ok(())
}

fn swap(target: &Target) -> Result<(), &'static str> {
    if target.backup.exists() { fs::remove_dir_all(&target.backup).map_err(|_| "backup_remove")?; }
    if target.destination.exists() { fs::rename(&target.destination, &target.backup).map_err(|_| "target_backup")?; }
    if fs::rename(&target.staged, &target.destination).is_err() {
        if target.backup.exists() { let _ = fs::rename(&target.backup, &target.destination); }
        return Err("target_replace");
    }
    Ok(())
}

fn rollback(done: &[&Target]) {
    for target in done.iter().rev() {
        let _ = fs::remove_dir_all(&target.destination);
        let _ = fs::rename(&target.backup, &target.destination);
    }
}

#[cfg(windows)]
fn wait_process(pid: Option<u32>, timeout: u64, force: bool) -> Result<(), &'static str> {
    use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::{OpenProcess, TerminateProcess, WaitForSingleObject}};
    let Some(pid) = pid else { return Ok(()); };
    let handle = unsafe { OpenProcess(0x00100000 | 0x0001, 0, pid) };
    if handle.is_null() { return Ok(()); }
    let result = unsafe { WaitForSingleObject(handle, timeout.saturating_mul(1000) as u32) };
    if result == 0 { unsafe { CloseHandle(handle); } return Ok(()); }
    if !force { unsafe { CloseHandle(handle); } return Err("process_timeout"); }
    let killed = unsafe { TerminateProcess(handle, 1) != 0 };
    let result = if killed { unsafe { WaitForSingleObject(handle, 5000) } } else { 1 };
    unsafe { CloseHandle(handle); }
    if result == 0 { Ok(()) } else { Err("process_terminate_failed") }
}

#[cfg(not(windows))]
fn wait_process(_: Option<u32>, _: u64, _: bool) -> Result<(), &'static str> { Err("unsupported") }

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::{SystemTime, UNIX_EPOCH}};

    fn folder(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("plughelm-update-{name}-{}", SystemTime::now()
            .duration_since(UNIX_EPOCH).unwrap().as_nanos()))
    }

    #[test]
    fn swaps_a_staged_directory_and_commits_journal() {
        let root = folder("swap");
        let temp = root.join("temp");
        let destination = root.join("app");
        let staged = temp.join("staged");
        let backup = temp.join("backup");
        fs::create_dir_all(&destination).unwrap();
        fs::create_dir_all(&staged).unwrap();
        fs::write(destination.join("version"), "old").unwrap();
        fs::write(staged.join("version"), "new").unwrap();
        let plan = UpdatePlan {
            root: root.clone(), temp: temp.clone(), manager_pid: None, runtime_pid: None, restart: None,
            force: false, timeout_seconds: 1,
            targets: vec![Target { destination: destination.clone(), staged, backup }],
        };
        replace(&plan).unwrap();
        assert_eq!(fs::read_to_string(destination.join("version")).unwrap(), "new");
        assert_eq!(fs::read_to_string(temp.join("update-state")).unwrap(), "committed");
        assert!(!temp.join("backup").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_a_staged_directory_outside_temp() {
        let root = folder("reject");
        let temp = root.join("temp");
        let staged = root.join("outside");
        fs::create_dir_all(&staged).unwrap();
        let plan = UpdatePlan {
            root: root.clone(), temp, manager_pid: None, runtime_pid: None, restart: None,
            force: false, timeout_seconds: 1,
            targets: vec![Target { destination: root.join("app"), staged, backup: root.join("backup") }],
        };
        assert_eq!(replace(&plan), Err("update_path_invalid"));
        let _ = fs::remove_dir_all(root);
    }
}
