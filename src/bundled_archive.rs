//! 內嵌在主程式裡的 zip（內建 server 的前端與 hook 程式，見 backend.rs）
//! 第一次用到時解到小程式資料夾，之後內容沒變就直接用。
//!
//! zip 裡要有 `bundle-id.txt`：它決定解到哪個資料夾，內容一變 id 就變。
//! 解壓縮不會清舊版本的資料夾：quick-swap 時舊版工坊還開著 server、正從它的資料夾送網頁。
//! 確定沒人在用時由呼叫端呼叫 [`remove_other_versions_of`]。

use std::{
    fs,
    io::{self, Cursor, Read},
    path::{Path, PathBuf},
};
use zip::ZipArchive;

const BUNDLE_ID_FILE: &str = "bundle-id.txt";
/// 解壓縮完才寫；沒有它代表上次中途被關掉，要重來
const COMPLETE_MARKER: &str = ".complete";
/// 單一檔案解壓縮後的上限，擋壓縮炸彈（內附檔案最大的是 hook 程式，幾 MB；上限留寬）
const MAX_ENTRY_BYTES: u64 = 200_000_000;

pub struct Extract<'a> {
    pub bytes: &'a [u8],
    /// 各版本資料夾的上一層（例如 `<app_dir>/runtime`）；裡面別的版本會被清掉
    pub root: &'a Path,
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
        .map_err(|e| format!("內嵌的壓縮檔缺 {BUNDLE_ID_FILE}：{e}"))?;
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

/// 解壓縮到 `<root>/<bundle-id>/`，回傳那個資料夾。
/// 先解到暫存資料夾、完成才改名：中途被關掉或兩個工坊同時第一次啟動都不會留下半套
pub fn ensure_extracted(Extract { bytes, root }: Extract) -> Result<PathBuf, String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("內嵌的檔案不是有效的壓縮檔：{e}"))?;
    let id = read_bundle_id(&mut archive)?;
    let target = root.join(&id);
    if is_complete(&target) {
        return Ok(target);
    }

    let staging = root.join(format!("{id}.tmp-{}", std::process::id()));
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
            return Err(format!("換上解壓縮好的資料夾失敗：{e}"));
        }
    }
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

/// 清掉 `keep`（[`ensure_extracted`] 回傳的資料夾）以外的版本；刪不掉（還有程式在用）就留著，下次再清
pub fn remove_other_versions_of(keep: &Path) {
    let (Some(root), Some(keep_id)) = (keep.parent(), keep.file_name().and_then(|name| name.to_str())) else {
        return;
    };
    remove_other_versions(root, keep_id);
}

fn remove_other_versions(root: &Path, keep_id: &str) {
    let Ok(entries) = fs::read_dir(root) else {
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

    const PROGRAM: &str = "program.exe";

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pa-archive-test-{name}-{}", std::process::id()));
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

    fn extract(bytes: &[u8], root: &Path) -> Result<PathBuf, String> {
        ensure_extracted(Extract { bytes, root })
    }

    #[test]
    fn extracts_once_and_reuses_the_folder() {
        let root = temp_dir("reuse");
        let zip = build_zip(&[
            (BUNDLE_ID_FILE, b"node22-pa1-test-r1\n"),
            (PROGRAM, b"fake program"),
            ("server/node_modules/pixel-agents/dist/cli.js", b"// cli"),
        ]);
        let dir = extract(&zip, &root).unwrap();
        assert_eq!(dir, root.join("node22-pa1-test-r1"));
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"fake program");
        assert!(dir.join("server/node_modules/pixel-agents/dist/cli.js").is_file());
        assert!(is_complete(&dir));

        // 第二次不重解：把檔案改掉，內容要維持被改過的樣子
        fs::write(dir.join(PROGRAM), b"changed").unwrap();
        assert_eq!(extract(&zip, &root).unwrap(), dir);
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"changed");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn drops_old_versions_but_keeps_other_instances_staging_folders() {
        let root = temp_dir("stale");
        fs::create_dir_all(root.join("old-version")).unwrap();
        fs::create_dir_all(root.join("new-id.tmp-99999")).unwrap();
        let zip = build_zip(&[(BUNDLE_ID_FILE, b"new-id"), (PROGRAM, b"x")]);
        let dir = extract(&zip, &root).unwrap();
        // 解壓縮本身不清：舊版工坊可能還在用
        assert!(root.join("old-version").exists());
        remove_other_versions_of(&dir);
        assert!(!root.join("old-version").exists());
        assert!(root.join("new-id.tmp-99999").exists());
        assert!(root.join("new-id").is_dir());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn redoes_a_folder_left_half_done() {
        let root = temp_dir("half");
        let half = root.join("half-id");
        fs::create_dir_all(&half).unwrap();
        fs::write(half.join("leftover.txt"), b"x").unwrap();
        let zip = build_zip(&[(BUNDLE_ID_FILE, b"half-id"), (PROGRAM, b"node")]);
        let dir = extract(&zip, &root).unwrap();
        assert!(is_complete(&dir));
        assert!(!dir.join("leftover.txt").exists());
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"node");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_unsafe_archives_and_leaves_nothing_behind() {
        let parent = temp_dir("unsafe");
        let root = parent.join("bundles");
        let traversal = build_zip(&[(BUNDLE_ID_FILE, b"evil-id"), ("../escaped.txt", b"x")]);
        assert!(extract(&traversal, &root).is_err());
        assert!(!root.join("escaped.txt").exists());
        assert!(!parent.join("escaped.txt").exists());
        assert!(fs::read_dir(&root).map(|mut d| d.next().is_none()).unwrap_or(true));

        for bad_id in ["../up", "a/b", "", "has space"] {
            let zip = build_zip(&[(BUNDLE_ID_FILE, bad_id.as_bytes())]);
            assert!(extract(&zip, &root).is_err(), "{bad_id:?} 不該被接受");
        }
        assert!(extract(b"not a zip", &root).is_err());
        let _ = fs::remove_dir_all(&parent);
    }

    #[cfg(unix)]
    #[test]
    fn keeps_the_executable_bit() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_dir("mode");
        let zip = build_zip(&[(BUNDLE_ID_FILE, b"mode-id"), (PROGRAM, b"node")]);
        let dir = extract(&zip, &root).unwrap();
        let mode = fs::metadata(dir.join(PROGRAM)).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111);
        let _ = fs::remove_dir_all(&root);
    }
}
