use super::*;
use std::io::Write;

/// 验证来源和包内容的检查不依赖具体应用标识。
#[test]
fn source_and_package_validation_are_generic() {
    for url in [
        "github:owner/repo",
        "https://github.com/owner/repo.git",
        "owner/repo",
    ] {
        assert_eq!(repo(url).unwrap(), "owner/repo");
    }
    assert!(repo("https://github.com/owner/../repo").is_err());
    assert!(repo("https://example.com/owner/repo").is_err());
    let manifest=b"id: sample.app\nversion: 1.2.3\nplatform: windows\nabi: 1\nentry: entry.dll\nmetadata:\n  distribution.source: github:owner/repo\n";
    let sha = |b: &[u8]| format!("{:x}", Sha256::digest(b));
    let index = serde_json::json!({"id":"sample.app","platform":"windows","version":"1.2.3",
        "files":{"plugin.yml":sha(manifest),"entry.dll":sha(b"good"),"resources/wallpapers/day.jpg":sha(b"picture")}});
    let mut candidate = Candidate {
        info: serde_json::from_value(index.clone()).unwrap(),
        repo: "owner/repo".into(),
        base: String::new(),
    };
    let archive = |dll: &[u8]| {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [
            ("release.json", index.to_string().as_bytes()),
            ("app/plugin.yml", manifest),
            ("app/entry.dll", dll),
            ("app/resources/wallpapers/day.jpg", b"picture"),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    };
    let home = std::env::temp_dir().join(format!("ph-package-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    unpack(&archive(b"good"), &candidate, &home.join("ok")).unwrap();
    assert_eq!(
        fs::read(home.join("ok/resources/wallpapers/day.jpg")).unwrap(),
        b"picture"
    );
    assert!(
        unpack(&archive(b"bad"), &candidate, &home.join("bad"))
            .unwrap_err()
            .to_string()
            .contains("SHA-256")
    );
    candidate
        .info
        .files
        .insert("entry.dll".into(), sha(b"other"));
    assert!(unpack(&archive(b"good"), &candidate, &home.join("other")).is_err());
    assert!(!home.join("other").exists());
    fs::remove_dir_all(home).unwrap();
}
