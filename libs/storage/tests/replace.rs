use plughelm_storage::replace;
use std::{fs, io};

/// 模拟落盘与提交之间的外部编辑；验证只删除自己创建的临时文件。
#[test]
fn preserve_foreign_edits() {
    let dir = std::env::temp_dir().join(format!("ph-write-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("草稿.yml");
    replace(&path, b"original", || Ok(())).unwrap();
    assert!(
        replace(&path, b"new", || {
            fs::write(&path, b"other")?;
            Err(io::Error::other("conflict"))
        })
        .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), b"other");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    let pending = dir.join(format!("草稿.yml.{}.pending", std::process::id()));
    fs::write(&pending, b"occupied").unwrap();
    assert!(replace(&path, b"again", || Ok(())).is_err());
    assert_eq!(fs::read(&pending).unwrap(), b"occupied");
    fs::remove_file(pending).unwrap();
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
}
