//! 內附的執行環境：Node.js 加上已裝好的 pixel-agents，使用者不用自己裝 Node。
//!
//! 內嵌只在發布打包時開（`scripts/build-runtime.py` 產生 runtime.zip，`PA_RUNTIME_ZIP` 指到它，
//! build.rs 會發出 `pa_runtime` cfg）；平常 `cargo build` 沒有內嵌，呼叫端要退回「用系統的 node／npx」。
//! 第一次啟動解壓縮到小程式資料夾的 `runtime/<bundle-id>/`，之後版本沒變就直接用。

use std::{
    fs,
    io::{self, Cursor, Read},
    path::{Path, PathBuf},
};
use zip::ZipArchive;

#[cfg(pa_runtime)]
const RUNTIME_ZIP: Option<&[u8]> = Some(include_bytes!(env!("PA_RUNTIME_ZIP_ABS")));
#[cfg(not(pa_runtime))]
const RUNTIME_ZIP: Option<&[u8]> = None;

const RUNTIMES_DIR: &str = "runtime";
const BUNDLE_ID_FILE: &str = "bundle-id.txt";
/// 解壓縮完才寫；沒有它代表上次中途被關掉，要重來
const COMPLETE_MARKER: &str = ".complete";
const NODE_FILE: &str = if cfg!(windows) { "node.exe" } else { "node" };
/// 單一檔案解壓縮後的上限，擋壓縮炸彈（內附檔案最大的是 node 本身，約 90 MB）
const MAX_ENTRY_BYTES: u64 = 200_000_000;

/// 解壓縮好、可以直接用的內附執行環境
pub struct Runtime {
    dir: PathBuf,
}

impl Runtime {
    pub fn node(&self) -> PathBuf {
        self.dir.join(NODE_FILE)
    }

    #[cfg(test)]
    pub fn at(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// pixel-agents 的啟動檔，用內附的 node 執行
    pub fn server_cli(&self) -> PathBuf {
        self.dir
            .join("server")
            .join("node_modules")
            .join("pixel-agents")
            .join("dist")
            .join("cli.js")
    }

    /// 放進 agent 的 PATH：終端機裡的 hook、`node ...am.mjs` 才找得到 node
    pub fn bin_dir(&self) -> &Path {
        &self.dir
    }
}

/// 這個執行檔有沒有內附 runtime（開發版沒有）
pub fn is_bundled() -> bool {
    RUNTIME_ZIP.is_some()
}

/// 準備好內附的 runtime：沒內嵌回 Ok(None)；解壓縮失敗回 Err，呼叫端再退回系統的 node
pub fn prepare(app_dir: &Path) -> Result<Option<Runtime>, String> {
    let Some(bytes) = RUNTIME_ZIP else {
        return Ok(None);
    };
    ensure_extracted(bytes, app_dir).map(|dir| Some(Runtime { dir }))
}

fn is_complete(dir: &Path) -> bool {
    dir.join(COMPLETE_MARKER).is_file()
}

/// bundle-id 會變成資料夾名稱，只收單純字元，不讓壓縮檔內容決定路徑
fn is_valid_bundle_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn read_bundle_id(archive: &mut ZipArchive<Cursor<&[u8]>>) -> Result<String, String> {
    let mut entry = archive
        .by_name(BUNDLE_ID_FILE)
        .map_err(|e| format!("內附的 runtime 缺 {BUNDLE_ID_FILE}：{e}"))?;
    let mut text = String::new();
    entry
        .read_to_string(&mut text)
        .map_err(|e| format!("讀不到 {BUNDLE_ID_FILE}：{e}"))?;
    let id = text.trim().to_string();
    if is_valid_bundle_id(&id) {
        Ok(id)
    } else {
        Err(format!("{BUNDLE_ID_FILE} 的內容不合法：{id:?}"))
    }
}

/// 解壓縮到 `<app_dir>/runtime/<bundle-id>/`，回傳那個資料夾。
/// 先解到暫存資料夾、完成才改名：中途被關掉或兩個工坊同時第一次啟動都不會留下半套
fn ensure_extracted(bytes: &[u8], app_dir: &Path) -> Result<PathBuf, String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("內附的 runtime 不是有效的壓縮檔：{e}"))?;
    let id = read_bundle_id(&mut archive)?;
    let runtimes = app_dir.join(RUNTIMES_DIR);
    let target = runtimes.join(&id);
    if is_complete(&target) {
        remove_other_versions(&runtimes, &id);
        return Ok(target);
    }

    let staging = runtimes.join(format!("{id}.tmp-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| format!("建立 {} 失敗：{e}", staging.display()))?;
    let extracted = extract_all(&mut archive, &staging).and_then(|()| {
        fs::write(staging.join(COMPLETE_MARKER), b"").map_err(|e| format!("寫入完成記號失敗：{e}"))
    });
    if let Err(e) = extracted {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }

    // 上次中途留下的不完整資料夾（沒有完成記號）擋在目標位置時先清掉
    if target.exists() && !is_complete(&target) {
        let _ = fs::remove_dir_all(&target);
    }
    match fs::rename(&staging, &target) {
        Ok(()) => {}
        // 另一個工坊剛好先改名成功：用它的就好
        Err(_) if is_complete(&target) => {
            let _ = fs::remove_dir_all(&staging);
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(format!("換上解壓縮好的 runtime 失敗：{e}"));
        }
    }
    remove_other_versions(&runtimes, &id);
    Ok(target)
}

fn extract_all(archive: &mut ZipArchive<Cursor<&[u8]>>, dir: &Path) -> Result<(), String> {
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| format!("讀取壓縮檔第 {index} 項失敗：{e}"))?;
        // name() 在名稱不是合法 UTF-8 時會回錯誤，訊息用原始位元組轉出來的文字就好
        let entry_name = String::from_utf8_lossy(entry.name_raw()).into_owned();
        // 擋 zip-slip：含 `..` 或絕對路徑的名稱不收
        let relative = entry
            .enclosed_name()
            .ok_or_else(|| format!("壓縮檔裡有不安全的路徑：{entry_name}"))?;
        let path = dir.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&path).map_err(|e| format!("建立 {} 失敗：{e}", path.display()))?;
            continue;
        }
        if entry.size() > MAX_ENTRY_BYTES {
            return Err(format!("壓縮檔裡的 {entry_name} 太大（{} 位元組）", entry.size()));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("建立 {} 失敗：{e}", parent.display()))?;
        }
        let mut file = fs::File::create(&path).map_err(|e| format!("建立 {} 失敗：{e}", path.display()))?;
        // 以實際讀到的量為準，不信任標頭宣告的大小
        let copied = io::copy(&mut (&mut entry).take(MAX_ENTRY_BYTES + 1), &mut file)
            .map_err(|e| format!("解壓縮 {} 失敗：{e}", path.display()))?;
        if copied > MAX_ENTRY_BYTES {
            return Err(format!("壓縮檔裡的 {entry_name} 解開後超過上限"));
        }
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(mode & 0o777))
                .map_err(|e| format!("設定 {} 的權限失敗：{e}", path.display()))?;
        }
    }
    Ok(())
}

/// 清掉舊版本解壓縮的資料夾；刪不掉（還有程式在用）就留著，下次再清
fn remove_other_versions(runtimes: &Path, keep_id: &str) {
    let Ok(entries) = fs::read_dir(runtimes) else {
        return;
    };
    let own_staging_prefix = format!("{keep_id}.tmp-");
    entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            // 同版本另一個工坊可能正在解壓縮的暫存資料夾不能動
            name != keep_id && !name.starts_with(&own_staging_prefix)
        })
        .for_each(|entry| {
            let _ = fs::remove_dir_all(entry.path());
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pa-runtime-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .unix_permissions(0o755);
        for (name, content) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn extracts_once_and_reuses_the_folder() {
        let app_dir = temp_dir("reuse");
        let zip = build_zip(&[
            (BUNDLE_ID_FILE, b"node22-pa1-test-r1\n"),
            (NODE_FILE, b"fake node"),
            ("server/node_modules/pixel-agents/dist/cli.js", b"// cli"),
        ]);
        let dir = ensure_extracted(&zip, &app_dir).unwrap();
        assert_eq!(dir, app_dir.join("runtime").join("node22-pa1-test-r1"));
        assert_eq!(fs::read(dir.join(NODE_FILE)).unwrap(), b"fake node");
        assert!(dir.join("server/node_modules/pixel-agents/dist/cli.js").is_file());
        assert!(is_complete(&dir));

        // 第二次不重解：把檔案改掉，內容要維持被改過的樣子
        fs::write(dir.join(NODE_FILE), b"changed").unwrap();
        assert_eq!(ensure_extracted(&zip, &app_dir).unwrap(), dir);
        assert_eq!(fs::read(dir.join(NODE_FILE)).unwrap(), b"changed");
        let _ = fs::remove_dir_all(&app_dir);
    }

    #[test]
    fn drops_old_versions_but_keeps_other_instances_staging_folders() {
        let app_dir = temp_dir("stale");
        let runtimes = app_dir.join("runtime");
        fs::create_dir_all(runtimes.join("old-version")).unwrap();
        fs::create_dir_all(runtimes.join("new-id.tmp-99999")).unwrap();
        let zip = build_zip(&[(BUNDLE_ID_FILE, b"new-id"), (NODE_FILE, b"x")]);
        ensure_extracted(&zip, &app_dir).unwrap();
        assert!(!runtimes.join("old-version").exists());
        assert!(runtimes.join("new-id.tmp-99999").exists());
        assert!(runtimes.join("new-id").is_dir());
        let _ = fs::remove_dir_all(&app_dir);
    }

    #[test]
    fn redoes_a_folder_left_half_done() {
        let app_dir = temp_dir("half");
        let half = app_dir.join("runtime").join("half-id");
        fs::create_dir_all(&half).unwrap();
        fs::write(half.join("leftover.txt"), b"x").unwrap();
        let zip = build_zip(&[(BUNDLE_ID_FILE, b"half-id"), (NODE_FILE, b"node")]);
        let dir = ensure_extracted(&zip, &app_dir).unwrap();
        assert!(is_complete(&dir));
        assert!(!dir.join("leftover.txt").exists());
        assert_eq!(fs::read(dir.join(NODE_FILE)).unwrap(), b"node");
        let _ = fs::remove_dir_all(&app_dir);
    }

    #[test]
    fn rejects_unsafe_archives_and_leaves_nothing_behind() {
        let app_dir = temp_dir("unsafe");
        let traversal = build_zip(&[(BUNDLE_ID_FILE, b"evil-id"), ("../escaped.txt", b"x")]);
        assert!(ensure_extracted(&traversal, &app_dir).is_err());
        assert!(!app_dir.join("escaped.txt").exists());
        let runtimes = app_dir.join("runtime");
        assert!(fs::read_dir(&runtimes).map(|mut d| d.next().is_none()).unwrap_or(true));

        for bad_id in ["../up", "a/b", "", "has space"] {
            let zip = build_zip(&[(BUNDLE_ID_FILE, bad_id.as_bytes())]);
            assert!(ensure_extracted(&zip, &app_dir).is_err(), "{bad_id:?} 不該被接受");
        }
        assert!(ensure_extracted(b"not a zip", &app_dir).is_err());
        let _ = fs::remove_dir_all(&app_dir);
    }

    #[cfg(unix)]
    #[test]
    fn keeps_the_executable_bit() {
        use std::os::unix::fs::PermissionsExt;
        let app_dir = temp_dir("mode");
        let zip = build_zip(&[(BUNDLE_ID_FILE, b"mode-id"), (NODE_FILE, b"node")]);
        let dir = ensure_extracted(&zip, &app_dir).unwrap();
        let mode = fs::metadata(dir.join(NODE_FILE)).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111);
        let _ = fs::remove_dir_all(&app_dir);
    }

    #[test]
    fn dev_builds_have_no_bundled_runtime() {
        if !is_bundled() {
            assert!(prepare(&temp_dir("none")).unwrap().is_none());
        }
    }
}
