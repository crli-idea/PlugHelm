//! Manager's one-shot, offline installer. Linked by the distribution helper only.
//! The caller authenticates release bytes; policy never comes from the download.
use plughelm_protocol::catalog::{digest, scan};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn regular(root: &Path, file: &Path) -> Result<Vec<u8>> {
    if !file.starts_with(root)
        || !file.symlink_metadata()?.is_file()
        || file.canonicalize()? != file
    {
        return Err("unexpected path".into());
    }
    Ok(fs::read(file)?)
}

fn revise(input: &str, id: &str, before: [&[u8]; 2], after: [&[u8]; 2]) -> Result<String> {
    let mut policy: Value = serde_yaml_ng::from_str(input)?;
    let mut edited = input.to_owned();
    for ((field, old), new) in ["manifest", "module"].into_iter().zip(before).zip(after) {
        let hash = digest(old);
        let next = digest(new);
        let current = &mut policy["enabled"][id][field];
        if *current != hash {
            return Err("installed version not approved".into());
        }
        if hash != next {
            if edited.matches(&hash).count() != 1 {
                return Err("ambiguous policy".into());
            }
            edited = edited.replacen(&hash, &next, 1);
            *current = Value::String(next);
        }
    }
    if serde_yaml_ng::from_str::<Value>(&edited)? != policy {
        return Err("policy changed".into());
    }
    Ok(edited)
}

pub fn install(
    root: &Path,
    id: &str,
    manifest: Vec<u8>,
    module: Vec<u8>,
    binaries: Vec<(&str, Vec<u8>)>,
) -> Result<PathBuf> {
    let lock = File::options()
        .read(true)
        .write(true)
        .open(root.join(".plughelm.lock"))?;
    lock.try_lock().map_err(|_| "platform still running")?;
    let list = scan(root)?;
    let pkg = list
        .iter()
        .find(|p| p.id == id && p.status == "authorized")
        .ok_or("no authorized target")?;
    let entry = pkg.entry.as_ref().ok_or("no module")?;
    let spec = entry.with_file_name("plugin.yml");
    let policy = root.join("config.yml");
    let prior = regular(root, &spec)?;
    let old_module = regular(root, entry)?;
    let old: Value = serde_yaml_ng::from_slice(&prior)?;
    let new: Value = serde_yaml_ng::from_slice(&manifest)?;
    for field in [
        "id", "platform", "entry", "abi", "mode", "access", "uses", "provides", "queries",
        "actions",
    ] {
        if new[field] != old[field] {
            return Err("identity or permissions changed".into());
        }
    }
    let original = String::from_utf8(regular(root, &policy)?)?;
    let edited = revise(&original, id, [&prior, &old_module], [&manifest, &module])?;
    let mut files = vec![(spec, prior, manifest), (entry.clone(), old_module, module)];
    for (name, content) in binaries {
        let f = root.join(name);
        if f.parent() != Some(root) || f.extension() != Some(std::ffi::OsStr::new("exe")) {
            return Err("bad executable path".into());
        }
        files.push((f.clone(), regular(root, &f)?, content));
    }
    files.push((policy, original.into_bytes(), edited.into_bytes()));
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis();
    let backup = root.join(format!(".upgrade-{stamp}-{}", std::process::id()));
    fs::create_dir(&backup)?;
    let mut paths = vec![];
    for (i, (path, old, new)) in files.iter().enumerate() {
        paths.push(path.strip_prefix(root)?);
        for (suffix, bytes) in [("old", old), ("new", new)] {
            let mut f = File::create_new(backup.join(format!("{i}.{suffix}")))?;
            f.write_all(bytes)?;
            f.sync_all()?;
        }
    }
    fs::write(backup.join("paths.json"), serde_json::to_vec(&paths)?)?;
    let mut switched = 0;
    let result = (|| -> Result<()> {
        for (i, (path, old, _)) in files.iter().enumerate() {
            if regular(root, path)? != *old {
                return Err("file changed".into());
            }
            fs::rename(backup.join(format!("{i}.new")), path)?;
            switched += 1;
        }
        if !scan(root)?
            .iter()
            .any(|p| p.id == id && p.status == "authorized")
        {
            return Err("installed package refused".into());
        }
        Ok(())
    })();
    if let Err(err) = result {
        for (i, (path, _, _)) in files.iter().take(switched).enumerate().rev() {
            fs::rename(backup.join(format!("{i}.old")), path)?;
        }
        return Err(err);
    }
    Ok(backup)
}
