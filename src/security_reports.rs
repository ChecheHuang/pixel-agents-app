//! 「🛡 資安檢查」（security-check.js）的報告資料夾：`<repo>/.security-reports`。
//! 放在 repo 裡：Claude 不必另外要權限，檔案面板也直接看得到。報告列出還沒修的漏洞，不能不小心 commit 出去，
//! 所以由這裡先建好、放一個忽略全部的 .gitignore（做法跟 .answers 一樣）：不靠 Claude 記得做，也不改專案自己的 .gitignore

use std::path::{Path, PathBuf};

const REPORT_DIR: &str = ".security-reports";
const IGNORE_ALL: &str = "*\n";

fn prepare(repo: &Path) -> std::io::Result<PathBuf> {
    // git 給的路徑是正斜線：重組一次，送給 Claude 的路徑才不會正反斜線混著
    let dir: PathBuf = repo.join(REPORT_DIR).components().collect();
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(".gitignore"), IGNORE_ALL)?;
    Ok(dir)
}

/// 建好報告資料夾，回傳完整路徑
#[tauri::command]
pub async fn security_report_dir(dir: String) -> Result<String, String> {
    prepare(Path::new(&dir)).map(|path| path.to_string_lossy().into_owned()).map_err(|e| format!("建立報告資料夾失敗：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_never_show_up_in_git_status() {
        let repo = std::env::temp_dir().join(format!("pa-security-reports-{}", std::process::id()));
        std::fs::create_dir_all(&repo).unwrap();
        let git = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(&repo).args(args).output().unwrap();
        git(&["init", "-q"]);
        let dir = prepare(&repo).unwrap();
        std::fs::write(dir.join("change-2026-12-24-1530.md"), "report").unwrap();
        // 按第二次也要能用
        prepare(&repo).unwrap();
        let status = git(&["status", "--porcelain", "--untracked-files=all"]);
        std::fs::remove_dir_all(&repo).unwrap();
        assert!(status.status.success());
        assert_eq!(String::from_utf8_lossy(&status.stdout), "");
    }
}
