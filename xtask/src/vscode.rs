//! 把 VS Code 打开过的文件夹并入 winc 的最近目录。
//!
//! VS Code 给每个打开过的文件夹在 `User/workspaceStorage/<哈希>/` 下建一个目录，其中
//! `workspace.json` 的 `folder` 是文件夹的 `file://` 地址；目录里文件的最后修改时间当作最后
//! 打开的时间。远端文件夹、多根工作区（`.code-workspace`）和已不存在的文件夹不导入。

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use winc_config::{Json, State};

/// 按参数（`--from VS Code 的 User 目录`、`--dry-run`）导入。
pub fn import(args: &[String]) -> Result<bool, String> {
    let mut from = None;
    let mut dry_run = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--from" => from = Some(PathBuf::from(args.next().ok_or("--from 后面要跟目录")?)),
            "--dry-run" => dry_run = true,
            other => return Err(format!("vscode-recents 不认识参数 {other}")),
        }
    }
    let user = from
        .or_else(default_user_dir)
        .ok_or("找不到 VS Code 的 User 目录，用 --from 指定")?;
    let mut folders = opened_folders(&user.join("workspaceStorage"))?;
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.1));
    println!(
        "VS Code（{}）打开过 {} 个本机文件夹",
        user.display(),
        folders.len()
    );

    let state_path = winc_config::state_path().ok_or("找不到 winc 的状态文件")?;
    if dry_run {
        let state = State::load_from(&state_path);
        for (folder, _) in folders.iter().filter(|(f, _)| !state.recent.contains(f)) {
            println!("  {}", folder.display());
        }
        return Ok(true);
    }
    let mut added = 0;
    let (state, written) = State::update(&state_path, &State::default(), |state| {
        added = state.import_recent_folders(&folders);
    });
    written.map_err(|e| format!("写入 {} 失败：{e}", state_path.display()))?;
    println!(
        "并入 {added} 个，winc 最近目录现有 {} 个（{}）",
        state.recent.len(),
        state_path.display()
    );
    Ok(true)
}

/// 返回 VS Code 默认的 User 目录。
fn default_user_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        Some(home?.join("Library/Application Support/Code/User"))
    } else if cfg!(windows) {
        Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Code\\User"))
    } else {
        let config = (std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
            .or_else(|| Some(home?.join(".config")))?;
        Some(config.join("Code/User"))
    }
}

/// 返回 `storage`（`workspaceStorage`）中记下的、现在还存在的文件夹及其最后打开时间（Unix
/// 时间，微秒），每个文件夹一条。
fn opened_folders(storage: &Path) -> Result<Vec<(PathBuf, u64)>, String> {
    let entries =
        std::fs::read_dir(storage).map_err(|e| format!("读不了 {}：{e}", storage.display()))?;
    let mut folders: Vec<(PathBuf, u64)> = Vec::new();
    for dir in entries.flatten().map(|e| e.path()) {
        let Some(folder) = std::fs::read_to_string(dir.join("workspace.json"))
            .ok()
            .and_then(|text| Json::parse(&text))
            .and_then(|json| json.get("folder")?.as_str().and_then(file_uri_path))
            .filter(|folder| folder.is_dir())
        else {
            continue;
        };
        let time = last_modified(&dir);
        match folders.iter_mut().find(|(f, _)| *f == folder) {
            Some((_, known)) => *known = (*known).max(time),
            None => folders.push((folder, time)),
        }
    }
    Ok(folders)
}

/// 返回目录 `dir` 及其中文件最晚的修改时间（Unix 时间，微秒），读不出时为 1。
fn last_modified(dir: &Path) -> u64 {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let times = files.map(|e| e.path()).chain([dir.to_path_buf()]);
    let micros = |path: PathBuf| {
        let modified = std::fs::metadata(path).ok()?.modified().ok()?;
        Some(modified.duration_since(UNIX_EPOCH).ok()?.as_micros() as u64)
    };
    times.filter_map(micros).max().unwrap_or(1).max(1)
}

/// 把本机的 `file://` 地址转成路径；远端地址、带主机名的地址和解不开的地址返回 `None`。
fn file_uri_path(uri: &str) -> Option<PathBuf> {
    let path = percent_decode(uri.strip_prefix("file://")?.strip_prefix('/')?)?;
    if cfg!(windows) {
        // `file:///c%3A/Users/x` → `c:/Users/x`
        Some(PathBuf::from(path))
    } else {
        Some(PathBuf::from(format!("/{path}")))
    }
}

/// 解开 `%XX` 转义，结果不是 UTF-8 或转义不完整时返回 `None`。
fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn file_uris_become_local_paths() {
        assert_eq!(
            file_uri_path("file:///Users/bit/%E6%96%87%E6%A1%A3/a%20b"),
            Some(PathBuf::from("/Users/bit/文档/a b"))
        );
        assert_eq!(file_uri_path("vscode-remote://ssh-remote%2Bhost/x"), None);
        assert_eq!(file_uri_path("file://server/share"), None);
        assert_eq!(file_uri_path("file:///bad%2"), None);
    }
}
