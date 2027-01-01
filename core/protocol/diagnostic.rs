//! Best-effort Core diagnostics. App business logs stay in the App's own data tree.

use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

/// Append one machine-readable diagnostic line without making logging a startup dependency.
pub fn write(root: &Path, component: &str, event: &str, detail: &str) {
    let path = root.join("data").join("logs").join("plughelm.log");
    let Some(parent) = path.parent() else { return };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis())
        .unwrap_or_default();
    let line = format!(
        "ts={now} pid={} component={} event={} detail={} os={} arch={}\n",
        std::process::id(),
        field(component),
        field(event),
        field(detail),
        std::env::consts::OS,
        std::env::consts::ARCH,
    );
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) else {
        return;
    };
    let _ = file.write_all(line.as_bytes());
}

/// Record an event using the installed Core directory when it can be resolved.
pub fn record(component: &str, event: &str, detail: impl AsRef<str>) {
    if let Ok(root) = crate::catalog::root() {
        write(&root, component, event, detail.as_ref());
    }
}

/// Keep one diagnostic event on one physical line without escaping useful text.
fn field(value: &str) -> String {
    value
        .chars()
        .map(|ch| match ch {
            '\t' | '\r' | '\n' => ' ',
            _ => ch,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::write;
    use std::{fs, path::PathBuf};

    fn root() -> PathBuf {
        std::env::temp_dir().join(format!("plughelm-diagnostic-{}", std::process::id()))
    }

    #[test]
    fn appends_safe_lines_to_the_core_log() {
        let root = root();
        let _ = fs::remove_dir_all(&root);
        write(&root, "runtime", "start_failed", "id=a\nreason=load_failed");
        write(&root, "manager", "disconnected", "pipe\tclosed");
        let text = fs::read_to_string(root.join("data/logs/plughelm.log")).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(
            text.contains("component=runtime event=start_failed detail=id=a reason=load_failed")
        );
        assert!(text.contains("component=manager event=disconnected detail=pipe closed"));
        let _ = fs::remove_dir_all(root);
    }
}
