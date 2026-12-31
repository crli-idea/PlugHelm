use super::*;

/// 验证保存保留无关字段，并拒绝覆盖外部修改。
#[test]
fn edit_and_conflict() {
    let dir = std::env::temp_dir().join(format!("plughelm-config-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("config.yml");
    let mut config = Config::load(file.clone()).unwrap();
    assert!(!config.save(config.keys.clone(), 0, 0).unwrap());
    assert!(!file.exists());
    assert!(config.save(config.keys.clone(), 100, 0).unwrap());
    assert_eq!(Config::load(file.clone()).unwrap().delay, 100);
    let original = "# user\nright: menu # keep\ncustom:\n  extra: 88\ndouble_click_ms: 100 # ms\n";
    fs::write(&file, original).unwrap();
    assert!(config.save(config.keys.clone(), 200, 0).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
    assert_eq!(config.delay, 100);
    config.reload().unwrap();
    config.save(config.keys.clone(), 200, 0).unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        original.replace("100", "200")
    );
    let mut keys = config.keys.clone();
    keys[2] = "none".into();
    config.save(keys, 0, 0).unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        original.replace("100", "0").replace("menu", "none")
    );
    assert!(config.apply(config.keys.clone(), 0, true, 144).unwrap());
    assert!(!config.apply(config.keys.clone(), 0, true, 192).unwrap());
    assert_eq!(Config::load(file.clone()).unwrap().dpi, 144);
    assert!(fs::read_to_string(&file).unwrap().contains("# keep"));
    assert!(config.apply(config.keys.clone(), 0, false, 192).unwrap());
    assert_eq!(Config::load(file.clone()).unwrap().dpi, 0);
    assert!(config.apply(config.keys.clone(), 0, true, 17).is_err());
    for bad in [
        "default_dpi: -1",
        "left: 1",
        "right: same",
        "left: none\nleft: menu",
        "double_click_ms: 99",
        "[bad",
    ] {
        fs::write(&file, bad).unwrap();
        assert!(config.reload().is_err(), "{bad}");
        assert_eq!(fs::read_to_string(&file).unwrap(), bad);
    }
    fs::remove_file(file).unwrap();
    fs::remove_dir(dir).unwrap();
}
