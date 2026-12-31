use super::*;

/// 验证新实例启动失败后还原并重新启动原实例。
#[test]
fn failed_start_restores_and_restarts_original() {
    let home = std::env::temp_dir().join(format!("ph-rollback-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let dest = home.join("app");
    let backup = home.join("backup");
    let staged = home.join("next");
    for (dir, value) in [(&dest, "old"), (&staged, "new")] {
        fs::create_dir(dir).unwrap();
        fs::write(dir.join("entry"), value).unwrap();
    }
    let mut attempts = vec![];
    let result = activate(
        Target {
            dest: dest.clone(),
            old: backup.clone(),
            new: Some(staged),
        },
        true,
        || {
            let version = fs::read_to_string(dest.join("entry")).unwrap();
            attempts.push(version.clone());
            if version == "new" {
                Err("startup failed".into())
            } else {
                Ok(())
            }
        },
    );
    assert!(result.unwrap_err().to_string().contains("startup failed"));
    assert_eq!(attempts, ["new", "old"]);
    assert_eq!(fs::read_to_string(dest.join("entry")).unwrap(), "old");
    assert!(!backup.exists());
    fs::remove_dir_all(home).unwrap();
}
