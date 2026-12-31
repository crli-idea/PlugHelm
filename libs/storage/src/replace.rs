use std::{
    fs,
    io::{self, Write},
    path::Path,
};

/// 在目标目录独占创建临时文件，落盘后由调用方复核版本；失败只清理本次创建的文件。
pub fn replace(
    path: &Path,
    bytes: &[u8],
    verify: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(format!(".{}.pending", std::process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = result
        .and_then(|_| verify())
        .and_then(|_| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
