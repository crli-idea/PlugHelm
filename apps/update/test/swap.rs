use super::*;

/// 验证部分替换失败时恢复原文件并移除新增元数据。
#[test]
fn partial_core_swap_rolls_back_and_removes_new_metadata() {
    let root = std::env::temp_dir().join(format!("ph-partial-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let items = ["first", "second", "metadata"].map(|name| Target {
        dest: root.join(name),
        new: Some(root.join(format!("{name}.next"))),
        old: root.join(format!("{name}.saved")),
    });
    let [first, second, metadata] = items;
    let mut tx = Transaction::default();
    for item in [&first, &second] {
        fs::write(&item.dest, b"original").unwrap();
    }
    for item in [&first, &metadata] {
        fs::write(item.new.as_ref().unwrap(), b"next").unwrap();
    }
    tx.apply(first).unwrap();
    tx.apply(metadata).unwrap();
    assert!(tx.apply(second).is_err());
    tx.rollback().unwrap();
    for name in ["first", "second"] {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"original");
    }
    assert!(!root.join("metadata").exists());
    fs::remove_dir_all(root).unwrap();
}

/// 回滚期间原位置若出现其他文件，不得覆盖新文件或丢弃备份。
#[test]
fn rollback_preserves_occupied_destination() {
    let root = std::env::temp_dir().join(format!("ph-conflict-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let dest = root.join("entry");
    let old = root.join("backup");
    fs::write(&dest, b"original").unwrap();
    let mut tx = Transaction::default();
    tx.apply(Target {
        dest: dest.clone(),
        new: None,
        old: old.clone(),
    })
    .unwrap();
    fs::write(&dest, b"other").unwrap();
    assert_eq!(
        tx.rollback().unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&dest).unwrap(), b"other");
    assert_eq!(fs::read(&old).unwrap(), b"original");
    fs::remove_dir_all(root).unwrap();
}

/// 验证助手拒绝缺失、变更、额外及越界文件。
#[test]
fn helper_rejects_missing_changed_extra_and_escaped_files() {
    let root = std::env::temp_dir().join(format!("ph-stage-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let dir = root.join("payload");
    fs::create_dir(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let hash = format!("{:x}", Sha256::digest(b"approved"));
    let files = BTreeMap::from([("one".into(), hash.clone())]);
    assert!(verify(&dir, &files).is_err());
    fs::write(dir.join("one"), b"approved").unwrap();
    verify(&dir, &files).unwrap();
    fs::write(root.join("outside"), b"approved").unwrap();
    assert!(verify(&dir, &BTreeMap::from([("../outside".into(), hash)])).is_err());
    fs::write(dir.join("one"), b"modified").unwrap();
    assert!(verify(&dir, &files).is_err());
    fs::write(dir.join("one"), b"approved").unwrap();
    fs::write(dir.join("unexpected"), b"extra").unwrap();
    assert!(verify(&dir, &files).is_err());
    fs::remove_dir_all(root).unwrap();
}
