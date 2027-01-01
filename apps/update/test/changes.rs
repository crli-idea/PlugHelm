use super::*;
use crate::{
    install::{Job, encode, unpack},
    plan::plan,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::{
    io::{Cursor, Read, Write},
    net::TcpListener,
    process::Command,
};

fn doc(value: Value) -> Node {
    serde_json::from_value(value).unwrap()
}
fn zip(name: &str, bytes: &[u8]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    z.start_file(name, zip::write::SimpleFileOptions::default())
        .unwrap();
    z.write_all(bytes).unwrap();
    z.finish().unwrap().into_inner()
}
#[test]
fn group_wins_and_child_only_preserves_sibling() {
    let old = doc(
        json!({"children":[{"id":"pc","path":"custom","name":"电脑管理","asset":"pc.zip","children":[{"id":"a","name":"A","asset":"a.zip","version":"3"},{"id":"b","name":"B"}]}]}),
    );
    let mut new = old.clone();
    new.children[0].path = "new".into();
    new.children[0].children.pop();
    new.children[0].children[0].version = "1".into();
    let (after, ops) = plan(
        &old,
        &new,
        vec!["pc.a".into(), "pc".into()],
        Mode::Update,
        "",
    )
    .unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].path, PathBuf::from("custom"));
    assert!(after.find("pc.b").is_none());
    assert_eq!(after.find("pc.a").unwrap().version, "1");
    let (child, _) = plan(&old, &new, vec!["pc.a".into()], Mode::Update, "").unwrap();
    assert!(child.find("pc.b").is_some());
    assert!(plan(&old, &new, vec!["pc.b".into()], Mode::Remove, "").is_err());
    let (one, ops) = plan(
        &Node::default(),
        &old,
        vec!["pc.a".into()],
        Mode::Install,
        "tools",
    )
    .unwrap();
    assert_eq!(ops[0].path, PathBuf::from("custom").join("tools"));
    assert!(one.find("pc.b").is_none());
    let (full, _) = plan(&one, &old, vec!["pc".into()], Mode::Install, "").unwrap();
    assert!(full.find("pc.b").is_some());
    assert_eq!(full.find("pc.a").unwrap().folder(), "tools");
    assert!(!full.find("pc").unwrap().fields.contains_key("partial"));
    assert_eq!(
        serde_yaml_ng::from_str::<Node>(&encode(&json!(one))).unwrap(),
        one
    );
}
#[test]
fn rejects_corruption_before_extraction_and_escape() {
    let temp = tempfile::tempdir().unwrap();
    let p = temp.path().join("stage");
    let data = zip("../outside", b"test");
    assert!(unpack(&data, "bad", &p).is_err());
    assert!(!p.exists());
    assert!(unpack(&data, &format!("{:x}", Sha256::digest(&data)), &p).is_err());
    assert!(!temp.path().join("outside").exists());
}
#[test]
fn real_session_install_revert_and_remove() -> Result<()> {
    let build = PathBuf::from(
        std::env::var_os("PH_TEST_BIN").context("set PH_TEST_BIN to the Windows staging build")?,
    );
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let manager = root.join("plughelm.exe");
    fs::copy(build.join("plughelm.exe"), &manager)?;
    fs::copy(
        build.join("plughelm-runtime.exe"),
        root.join("plughelm-runtime.exe"),
    )?;
    let file = root.join("data/plugin.yml");
    fs::create_dir_all(root.join("data/pc/app1"))?;
    let private = root.join("data/pc/app1/config.yml");
    fs::write(&private, b"keep: true")?;
    fs::write(&file, "children: []")?;
    let good = zip("demo.dll", &fs::read(build.join("plughelm_control.dll"))?);
    let bad = zip("demo.dll", b"not a module");
    let server = TcpListener::bind("127.0.0.1:0")?;
    let base = format!("http://{}", server.local_addr()?);
    let releases = BTreeMap::from([(
        "example/demo".to_owned(),
        repository::Release {
            assets: BTreeMap::from([("one.zip".to_owned(), format!("{base}/one.zip"))]),
        },
    )]);
    let mut original = String::new();
    for (i, (mode, bytes)) in [
        (Mode::Install, &good),
        (Mode::Update, &bad),
        (Mode::Update, &good),
        (Mode::Remove, &good),
    ]
    .into_iter()
    .enumerate()
    {
        let before = fs::read_to_string(&file)?;
        let old = serde_yaml_ng::from_str::<Node>(&before)?;
        let remote = doc(
            json!({"children":[{"id":"pc","name":"PC","children":[{"id":"app1","name":"Demo","entry":"demo.dll","version":i.to_string(),"source":"example/demo","abi":1,"platform":"windows","mode":"resident","actions":{},"context":true,"asset":"one.zip","sha256":format!("{:x}",Sha256::digest(bytes))}]}]}),
        );
        let (next, changes) = plan(&old, &remote, vec!["pc.app1".into()], mode, "")?;
        let stage = tempfile::tempdir_in(&root)?;
        if mode != Mode::Remove {
            let listener = server.try_clone()?;
            let body = bytes.clone();
            std::thread::spawn(move || {
                let (mut s, _) = listener.accept().unwrap();
                let mut req = [0; 2048];
                let _ = s.read(&mut req).unwrap();
                write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                s.write_all(&body).unwrap();
            });
        }
        let job = Job::prepare(
            manager.clone(),
            before.clone(),
            &next,
            &changes,
            stage.path(),
            &releases,
            &[],
        )?;
        let result = job.apply(None);
        if i == 1 {
            assert!(result.is_err());
            assert_eq!(fs::read_to_string(&file)?, original);
            assert_eq!(
                fs::read(root.join("plugins/pc/app1/demo.dll"))?,
                fs::read(build.join("plughelm_control.dll"))?
            );
        } else {
            result?;
            original = fs::read_to_string(&file)?;
        }
        assert_eq!(fs::read(&private)?, b"keep: true");
    }
    assert!(!root.join("plugins/pc/app1").exists());
    assert!(Command::new(manager).status()?.success());
    Ok(())
}

#[test]
fn pinned_release_recursion_and_custom_parent_path() -> Result<()> {
    let build = PathBuf::from(
        std::env::var_os("PH_TEST_BIN").context("set PH_TEST_BIN to the Windows staging build")?,
    );
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let manager = root.join("plughelm.exe");
    for exe in ["plughelm.exe", "plughelm-runtime.exe"] {
        fs::copy(build.join(exe), root.join(exe))?;
    }
    fs::create_dir_all(root.join("data/PC/Personal"))?;
    let config = root.join("data/PC/Personal/config.yml");
    fs::write(&config, "keep: true")?;
    let binary = fs::read(build.join("plughelm_control.dll"))?;
    let parent = zip("published/view.dll", &binary);
    let leaf = zip("view.dll", &binary);
    let manifest = json!({"id":"pc","path":"PC","name":"PC","version":"2","asset":"pc.zip","sha256":format!("{:x}",Sha256::digest(&parent)),"children":[{"path":"published","manifest":"view.plugin.yml"}]});
    let child = json!({"id":"view","name":"View","version":"2","asset":"view.zip","sha256":format!("{:x}",Sha256::digest(&leaf)),"platform":"windows","mode":"resident","entry":"view.dll","abi":1,"context":true,"actions":{}});
    let server = TcpListener::bind("127.0.0.1:0")?;
    let mut catalog = repository::Catalog::default();
    let repo = "example/app".to_string();
    catalog.releases.insert(
        repo.clone(),
        repository::Release {
            assets: BTreeMap::from([
                (
                    "plugin.yml".to_owned(),
                    format!("http://{}/plugin.yml", server.local_addr()?),
                ),
                (
                    "view.plugin.yml".to_owned(),
                    format!("http://{}/view.plugin.yml", server.local_addr()?),
                ),
                (
                    "view.zip".to_owned(),
                    format!("http://{}/view.zip", server.local_addr()?),
                ),
                (
                    "pc.zip".to_owned(),
                    format!("http://{}/pc.zip", server.local_addr()?),
                ),
            ]),
        },
    );
    let worker = std::thread::spawn(move || {
        for (path, bytes) in [
            ("plugin.yml", encode(&manifest).into_bytes()),
            ("view.plugin.yml", encode(&child).into_bytes()),
            ("view.zip", leaf),
            ("pc.zip", parent),
        ] {
            let (mut s, _) = server.accept().unwrap();
            let mut req = [0; 2048];
            let n = s.read(&mut req).unwrap();
            assert!(String::from_utf8_lossy(&req[..n]).starts_with(&format!("GET /{path} ")));
            write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .unwrap();
            s.write_all(&bytes).unwrap();
        }
    });
    let remote = catalog.load(&[repo])?;
    let file = root.join("data/plugin.yml");
    fs::write(&file, "children: []")?;
    for (keys, folder, mode) in [
        (vec!["pc.view".into()], "Personal", Mode::Install),
        (vec!["pc".into()], "", Mode::Install),
        (vec!["pc".into()], "", Mode::Remove),
    ] {
        let before = fs::read_to_string(&file)?;
        let old = serde_yaml_ng::from_str::<Node>(&before)?;
        let (next, changes) = plan(&old, &remote, keys, mode, folder)?;
        let stage = tempfile::tempdir_in(&root)?;
        Job::prepare(
            manager.clone(),
            before,
            &next,
            &changes,
            stage.path(),
            &catalog.releases,
            &[],
        )?
        .apply(None)?;
        assert_eq!(
            root.join("plugins/PC/Personal/view.dll").exists(),
            mode != Mode::Remove
        );
        assert_eq!(fs::read_to_string(&config)?, "keep: true");
    }
    worker.join().unwrap();
    Ok(())
}
