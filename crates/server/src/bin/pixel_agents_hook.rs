//! Claude Code 執行的小程式，取代 Node 版的 `claude-hook.js` 與 `claude-statusline.js`（hooks 區塊負責）。
//!
//! 用法（由 hooks 區塊寫進 `~/.claude/settings.json`，見 `pixel_agents_server::hooks` 的遷移規則）：
//! - `pixel-agents-hook hook`：每個 hook 事件，stdin 是事件 JSON。
//! - `pixel-agents-hook statusline [--wrap <base64url>]`：狀態列，stdin 是狀態列輸入 JSON。
//! - `pixel-agents-hook plugin zh-tw-context`／`plugin trim-build-output`：工坊 plugin 的兩個 hook。
//! - `pixel-agents-hook --version`：安裝時確認放好的程式能執行。
//!
//! 這裡只做「讀 stdin、看參數、決定結束碼」，邏輯在 `pixel_agents_server::hooks`（可以單元測試）。
//! 不認得的子指令、讀不到家目錄、讀不了 stdin，一律安靜地以 0 結束：Claude 不能因為工坊的問題報錯。

use std::io::{Read, Write};
use std::process::ExitCode;

use pixel_agents_server::core::paths::AppPaths;
use pixel_agents_server::hooks::delivery::{run_hook, run_statusline, wrapped_command, RunStatusline};
use pixel_agents_server::hooks::install::VERSION_FLAG;
use pixel_agents_server::hooks::plugin::{trim_build_output, zh_tw_context, TRIM_BUILD_OUTPUT, ZH_TW_CONTEXT};

/// 印到 stdout（Node 的 process.stdout.write，結尾不換行）。寫不出去時沒有地方回報，只能放棄。
fn print(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
}

fn read_stdin() -> Option<String> {
    let mut stdin = String::new();
    std::io::stdin().read_to_string(&mut stdin).ok().map(|_| stdin)
}

fn run_plugin(name: Option<&str>) -> ExitCode {
    match name {
        // Node 版不讀 stdin。
        Some(ZH_TW_CONTEXT) => print(&zh_tw_context()),
        Some(TRIM_BUILD_OUTPUT) => {
            let Some(stdin) = read_stdin() else { return ExitCode::SUCCESS };
            match trim_build_output(&stdin) {
                Ok(output) => print(&output),
                // 跟 Node 版的 JSON.parse 例外一樣：stderr 說明、結束碼 1（Claude 視為不阻擋的錯誤）。
                Err(error) => {
                    eprintln!("trim-build-output: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        _ => {}
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some(flag) if flag == VERSION_FLAG => {
            print(&format!("pixel-agents-hook {}\n", env!("CARGO_PKG_VERSION")));
            return ExitCode::SUCCESS;
        }
        Some("plugin") => return run_plugin(args.get(1).map(String::as_str)),
        _ => {}
    }
    let Some(paths) = AppPaths::from_env() else { return ExitCode::SUCCESS };
    let Some(stdin) = read_stdin() else { return ExitCode::SUCCESS };
    match args.first().map(String::as_str) {
        Some("hook") => {
            run_hook(&paths, &stdin);
            ExitCode::SUCCESS
        }
        Some("statusline") => {
            let cwd = std::env::current_dir().unwrap_or_else(|_| paths.home().to_path_buf());
            let code = run_statusline(RunStatusline { paths: &paths, stdin: &stdin, wrapped: wrapped_command(&args), cwd: &cwd });
            // 結束碼原樣傳回（跟 Node 的 process.exit(code) 一樣；Windows 的結束碼可以超過 255，不能用 ExitCode 截斷）。
            // 這裡沒有要清理的東西（自己沒寫 stdout），直接結束沒有副作用。
            std::process::exit(code)
        }
        _ => ExitCode::SUCCESS,
    }
}
