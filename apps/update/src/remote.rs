use reqwest::blocking::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Read, path::{Path, PathBuf}};
use zip::ZipArchive;

#[derive(Clone, Debug)]
pub struct Installed { pub id: String, pub version: String, pub source: Option<String>, pub path: PathBuf }
#[derive(Clone, Debug)]
pub struct Candidate { pub id: String, pub version: String, pub asset: String, pub url: String, pub files: BTreeMap<String, String> }

#[derive(Deserialize)] struct Release { assets: Vec<Asset> }
#[derive(Deserialize)] struct Asset { name: String, browser_download_url: String }
#[derive(Deserialize)] struct ReleaseIndex { id: String, version: String, files: BTreeMap<String, String> }

pub fn source_repo(source: &str) -> Option<(&str, &str)> {
    let value = source.strip_prefix("github:")?;
    let (owner, repo) = value.split_once('/')?;
    (owner.len() > 1 && repo.len() > 1 && !repo.contains('/')).then_some((owner, repo))
}

pub fn check(installed: &[Installed]) -> Result<Vec<Candidate>, String> {
    let client = Client::builder().user_agent("PlugHelm-update/0.1").build().map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    for app in installed {
        let Some(source) = app.source.as_deref().and_then(source_repo) else { continue };
        let releases = releases(&client, source.0, source.1)?;
        let current = semver::Version::parse(&app.version).map_err(|_| format!("invalid version {}", app.id))?;
        for release in releases {
            let Some(asset) = release.assets.iter().find(|a| a.name.ends_with(".zip")) else { continue };
            let Some(index) = download_index(&client, &asset.browser_download_url)? else { continue };
            if index.id != app.id || semver::Version::parse(&index.version).ok().is_none_or(|v| v <= current) { continue }
            found.push(Candidate { id: index.id, version: index.version, asset: asset.name.clone(), url: asset.browser_download_url.clone(), files: index.files });
            break;
        }
    }
    Ok(found)
}

pub fn available(source: &str) -> Result<Vec<Candidate>, String> {
    let (owner, repo) = source_repo(source).ok_or("source_invalid")?;
    let client = Client::builder().user_agent("PlugHelm-update/0.1").build().map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    for release in releases(&client, owner, repo)? {
        for asset in release.assets.iter().filter(|a| a.name.ends_with(".zip")) {
            if let Some(index) = download_index(&client, &asset.browser_download_url)? {
                found.push(Candidate { id: index.id, version: index.version, asset: asset.name.clone(), url: asset.browser_download_url.clone(), files: index.files });
            }
        }
    }
    Ok(found)
}

fn releases(client: &Client, owner: &str, repo: &str) -> Result<Vec<Release>, String> {
    let url = format!("https://api.github.com/repos/{owner}/{repo}/releases?per_page=20");
    client.get(url).send().map_err(|e| e.to_string())?.error_for_status().map_err(|e| e.to_string())?.json().map_err(|e| e.to_string())
}

fn download_index(client: &Client, url: &str) -> Result<Option<ReleaseIndex>, String> {
    let bytes = client.get(url).send().map_err(|e| e.to_string())?.error_for_status().map_err(|e| e.to_string())?.bytes().map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut file = match archive.by_name("release.json") { Ok(file) => file, Err(_) => return Ok(None) };
    let mut text = String::new(); file.read_to_string(&mut text).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map(Some).map_err(|e| e.to_string())
}

#[allow(dead_code)]
pub fn verify_package(path: &Path, expected: &Candidate) -> Result<(), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut index = String::new(); archive.by_name("release.json").map_err(|e| e.to_string())?.read_to_string(&mut index).map_err(|e| e.to_string())?;
    let actual: ReleaseIndex = serde_json::from_str(&index).map_err(|e| e.to_string())?;
    if actual.id != expected.id || actual.version != expected.version { return Err("release identity mismatch".into()); }
    for (name, digest) in actual.files {
        let mut item = archive.by_name(&format!("app/{name}")).map_err(|e| e.to_string())?;
        let mut bytes = Vec::new(); item.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        let got = format!("{:x}", Sha256::digest(bytes));
        if got != digest { return Err(format!("SHA-256 mismatch: {name}")); }
    }
    Ok(())
}

pub fn download_and_stage(candidate: &Candidate, temp: &Path) -> Result<PathBuf, String> {
    let client = Client::builder().user_agent("PlugHelm-update/0.1").build().map_err(|e| e.to_string())?;
    let bytes = client.get(&candidate.url).send().map_err(|e| e.to_string())?.error_for_status().map_err(|e| e.to_string())?.bytes().map_err(|e| e.to_string())?;
    let download = temp.join("downloads").join(format!("{}-{}.zip", candidate.id, candidate.version));
    std::fs::create_dir_all(download.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&download, &bytes).map_err(|e| e.to_string())?;
    verify_package(&download, candidate)?;
    let staged = temp.join("staged").join(&candidate.id).join("app");
    std::fs::create_dir_all(&staged).map_err(|e| e.to_string())?;
    let file = std::fs::File::open(&download).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|e| e.to_string())?;
    for name in candidate.files.keys() {
        let mut source = archive.by_name(&format!("app/{name}")).map_err(|e| e.to_string())?;
        let target = staged.join(name);
        if target.parent().unwrap() != staged { return Err("package path invalid".into()); }
        let mut output = std::fs::File::create(target).map_err(|e| e.to_string())?;
        std::io::copy(&mut source, &mut output).map_err(|e| e.to_string())?;
    }
    Ok(staged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write};

    #[test]
    fn source_and_package_validation_are_generic() {
        assert_eq!(source_repo("github:crli-idea/NetDesk"), Some(("crli-idea", "NetDesk")));
        assert!(source_repo("https://github.com/a/b").is_none());
        let root = std::env::temp_dir().join(format!("plughelm-remote-{}", std::process::id()));
        let path = root.join("demo.zip"); fs::create_dir_all(&root).unwrap();
        let file = fs::File::create(&path).unwrap(); let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default(); let bytes = b"fixture";
        zip.start_file("app/plugin.yml", options).unwrap(); zip.write_all(bytes).unwrap();
        let digest = format!("{:x}", Sha256::digest(bytes));
        let index = serde_json::json!({"id":"demo.echo","version":"0.1.2","files":{"plugin.yml":digest}});
        zip.start_file("release.json", options).unwrap(); zip.write_all(index.to_string().as_bytes()).unwrap(); zip.finish().unwrap();
        let candidate = Candidate { id: "demo.echo".into(), version: "0.1.2".into(), asset: "demo.zip".into(), url: String::new(), files: BTreeMap::new() };
        verify_package(&path, &candidate).unwrap(); let _ = fs::remove_dir_all(root);
    }
}
