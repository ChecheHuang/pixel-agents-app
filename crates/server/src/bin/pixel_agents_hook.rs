//! Claude Code 執行的小程式，取代 Node 版的 `claude-hook.js` 與 `claude-statusline.js`（hooks 區塊負責）。
//!
//! 用法（由 hooks 區塊寫進 `~/.claude/settings.json`，見 `pixel_agents_server::hooks` 的遷移規則）：
//! - `pixel-agents-hook hook`：每個 hook 事件，stdin 是事件 JSON。
//! - `pixel-agents-hook statusline [--wrap <base64url>]`：狀態列，stdin 是狀態列輸入 JSON。
//!
//! 這裡只做「讀 stdin、看參數、決定結束碼」，邏輯在 `pixel_agents_server::hooks::delivery`（可以單元測試）。
//! 不認得的子指令、讀不到家目錄、讀不了 stdin，一律安靜地以 0 結束：Claude 不能因為工坊的問題報錯。

use std::io::Read;
use std::process::ExitCode;

use pixel_agents_server::core::paths::AppPaths;
use pixel_agents_server::hooks::delivery::{run_hook, run_statusline, wrapped_command, RunStatusline};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(paths) = AppPaths::from_env() else { return ExitCode::SUCCESS };
    let mut stdin = String::new();
    if std::io::stdin().read_to_string(&mut stdin).is_err() {
        return ExitCode::SUCCESS;
    }
    match args.first().map(String::as_str) {
        Some("hook") => {
            run_hook(&paths, &stdin);
            ExitCode::SUCCESS
        }
        Some("statusline") => {
            let cwd = std::env::current_dir().unwrap_or_else(|_| paths.home().to_path_buf());
            let code = run_statusline(RunStatusline { paths: &paths, stdin: &stdin, wrapped: wrapped_command(&args), cwd: &cwd });
            // 結束碼只有 0～255 有意義；被包住的指令回傳超出範圍的值時當作失敗。
            ExitCode::from(u8::try_from(code).unwrap_or(1))
        }
        _ => ExitCode::SUCCESS,
    }
}
