//! Windows 專用的 claude 轉接程式。
//!
//! pixel-agents 1.6 在 Windows 用 node-pty 啟動 `claude` 時只找完全同名的檔案、不套 PATHEXT
//! （官方修正 PR #441／#454 尚未合併）。npm 全域安裝會在 nodejs 資料夾留一個沒副檔名的 bash 腳本
//! `claude`，被找到後執行失敗（exit code 2）。小程式把本程式以 `claude.exe` 放進排在 PATH 最前面的
//! 資料夾，這裡再依 PATH × PATHEXT 找出真正的 claude 執行。
//!
//! 另外替「+」開的 Claude 帶上小程式寫在上一層資料夾的 `--settings claude-settings.json`（正體中文回覆）
//! 與 `--plugin-dir plugin`（思考語言 hook、ask-me、connect-browser）。Mac 由 main.rs 產生的腳本做同一件事。
//!
//! 「開終端機」：小程式在上一層資料夾留下 `shell-launch` 記號（寫入時的 Unix 秒數），15 秒內有效、用一次就刪，
//! 這次就改開 shell（Git Bash 優先，沒有才用 PowerShell），不跑 claude。
//! Claude 結束後（按兩次 Ctrl+C、/exit）接著開 shell，角色留著，可以再打 claude 重新開始。
//! 記號內容是「秒數 browser」時是內建瀏覽器的角色：只印一行說明、一直等著，網頁由小程式疊在終端機位置上。
//!
//! IDE 連線：啟動 claude 前跟小黑工作室要一個連接埠（上一層資料夾的 ide/ 交換檔案，見 src/ide.rs），
//! 帶 CLAUDE_CODE_SSE_PORT 啟動，Claude 就把小黑工作室當 IDE，「📁 檔案」檢視選的程式碼它看得到。
//! 設定面板關掉（ide-bridge 寫 0）或小黑工作室沒回應就照原樣啟動。

#[cfg(windows)]
#[path = "../shell_choice.rs"]
mod shell_choice;

#[cfg(windows)]
fn main() {
    std::process::exit(windows_shim::run());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("claude-shim 只在 Windows 使用");
    std::process::exit(1);
}

#[cfg(windows)]
mod windows_shim {
    use std::{
        env,
        os::windows::process::CommandExt,
        path::{Path, PathBuf},
        process::Command,
    };

    const COMMAND_NAME: &str = "claude";
    const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";
    const EXIT_NOT_FOUND: i32 = 127;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(
            handler: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }

    /// Ctrl+C 會送給同一個 console 的所有程序；轉接程式要撐到 claude 自己決定結束，
    /// 用 handler（不會被子程序繼承）而不是 SetConsoleCtrlHandler(NULL) 的忽略旗標（會被繼承）
    unsafe extern "system" fn swallow_ctrl_event(_event: u32) -> i32 {
        1
    }

    fn is_same_dir(a: &Path, b: &Path) -> bool {
        match (a.canonicalize(), b.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }

    /// 依 PATH 順序找，同一個資料夾內依 PATHEXT 順序；跳過自己所在的資料夾避免無限遞迴
    fn find_real_claude(own_dir: &Path) -> Option<PathBuf> {
        let path = env::var_os("PATH")?;
        let pathext = env::var("PATHEXT").unwrap_or_else(|_| DEFAULT_PATHEXT.into());
        let exts: Vec<String> = pathext
            .split(';')
            .filter(|e| !e.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();

        env::split_paths(&path)
            .filter(|dir| !is_same_dir(dir, own_dir))
            .find_map(|dir| {
                exts.iter()
                    .map(|ext| dir.join(format!("{COMMAND_NAME}{ext}")))
                    .find(|candidate| candidate.is_file())
            })
    }

    fn is_batch_file(path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
            .unwrap_or(false)
    }

    /// 有空白或引號才加引號；參數只有旗標、UUID、路徑，不會有 cmd 的特殊字元（& | < > ^）
    fn quote_for_cmd(arg: &str) -> String {
        if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
            return arg.to_string();
        }
        format!("\"{}\"", arg.replace('"', "\\\""))
    }

    const SETTINGS_FILE: &str = "claude-settings.json";
    const PLUGIN_DIR: &str = "plugin";
    const SHELL_LAUNCH_FILE: &str = "shell-launch";
    const SHELL_LAUNCH_TTL_SECS: u64 = 15;

    const BROWSER_KIND: &str = "browser";
    /// shim 開的 shell 帶這個環境變數
    const IN_SHIM_SHELL_ENV: &str = "PIXEL_AGENTS_SHIM_SHELL";
    const CLAUDE_EXITED_NOTE: &str = "\n── Claude 已結束，這裡是終端機。打 claude 可以重新開始，打 exit 關掉這個角色 ──\n";

    const IDE_ENABLED_FILE: &str = "ide-bridge";
    const IDE_EXCHANGE_DIR: &str = "ide";
    const IDE_PORT_ENV: &str = "CLAUDE_CODE_SSE_PORT";
    /// 小黑工作室通常幾十毫秒就回；等不到就不連，不能讓 agent 卡著不開
    const IDE_REPLY_WAIT: std::time::Duration = std::time::Duration::from_secs(2);
    const IDE_REPLY_POLL: std::time::Duration = std::time::Duration::from_millis(50);

    /// 跟小黑工作室要 IDE 連接埠：寫 request-<自己的 pid>.json，等 reply-<pid>.json
    fn request_ide_port(own_dir: &Path) -> Option<u16> {
        let app_dir = own_dir.parent()?;
        let is_enabled = std::fs::read_to_string(app_dir.join(IDE_ENABLED_FILE)).map_or(true, |saved| saved.trim() != "0");
        if !is_enabled {
            return None;
        }
        let dir = app_dir.join(IDE_EXCHANGE_DIR);
        std::fs::create_dir_all(&dir).ok()?;
        let pid = std::process::id();
        let request = dir.join(format!("request-{pid}.json"));
        let reply = dir.join(format!("reply-{pid}.json"));
        let cwd = env::current_dir().ok()?;
        // 先寫暫存檔再改名：小黑工作室不會讀到寫一半的請求
        let temp = dir.join(format!("request-{pid}.tmp"));
        std::fs::write(&temp, serde_json::json!({ "cwd": cwd }).to_string()).ok()?;
        std::fs::rename(&temp, &request).ok()?;
        let deadline = std::time::Instant::now() + IDE_REPLY_WAIT;
        while std::time::Instant::now() < deadline {
            if let Ok(text) = std::fs::read_to_string(&reply) {
                let _ = std::fs::remove_file(&reply);
                return serde_json::from_str::<serde_json::Value>(&text).ok()?["port"].as_u64().and_then(|port| u16::try_from(port).ok());
            }
            std::thread::sleep(IDE_REPLY_POLL);
        }
        // 小黑工作室沒在處理（沒開、舊版）：收回請求，照原樣啟動
        let _ = std::fs::remove_file(&request);
        None
    }

    enum Launch {
        Claude,
        Shell,
        Browser,
    }

    /// 讀到記號就刪掉（只用一次）；在有效時間內才照記號開，否則照常跑 claude
    fn take_launch(own_dir: &Path) -> Launch {
        let Some(marker) = own_dir.parent().map(|dir| dir.join(SHELL_LAUNCH_FILE)) else {
            return Launch::Claude;
        };
        let Ok(content) = std::fs::read_to_string(&marker) else {
            return Launch::Claude;
        };
        let _ = std::fs::remove_file(&marker);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut parts = content.split_whitespace();
        let is_fresh = parts
            .next()
            .and_then(|armed| armed.parse::<u64>().ok())
            .is_some_and(|armed| now.saturating_sub(armed) <= SHELL_LAUNCH_TTL_SECS);
        match (is_fresh, parts.next()) {
            (false, _) => Launch::Claude,
            (true, Some(BROWSER_KIND)) => Launch::Browser,
            (true, _) => Launch::Shell,
        }
    }

    /// 瀏覽器角色的終端機：網頁疊在上面，這裡只要活著；關掉角色時 pixel-agents 會結束這個程序
    fn run_browser_placeholder() -> i32 {
        println!("🌐 內建瀏覽器（網頁顯示在這個位置；關掉這個角色就關閉瀏覽器）");
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }

    /// 開 shell。使用者的 bash 設定檔可能重排 PATH、把 shim 資料夾拿掉，打 claude 會跑到原本那支（少了中文設定與 IDE 連線），
    /// 所以用 bash 的「環境變數匯出函式」定義 claude 指回這支 shim（函式比 PATH 優先）。PowerShell 照 PATH，shim 本來就在最前面
    fn run_shell() -> i32 {
        let (shell, args) = crate::shell_choice::find_shell();
        let mut command = Command::new(&shell);
        command.args(&args).env(IN_SHIM_SHELL_ENV, "1");
        if let Ok(own) = env::current_exe() {
            let own = own.to_string_lossy().replace('\\', "/");
            command.env("BASH_FUNC_claude%%", format!("() {{ \"{own}\" \"$@\"; }}"));
        }
        match command.status() {
            Ok(status) => status.code().unwrap_or(1),
            Err(e) => {
                eprintln!("無法啟動 {}：{e}", shell.display());
                EXIT_NOT_FOUND
            }
        }
    }

    /// 小程式寫出的設定與 plugin（在 shim 資料夾的上一層）；檔案不在就不帶，照原樣啟動 claude
    fn app_args(own_dir: &Path) -> Vec<String> {
        let Some(app_dir) = own_dir.parent() else {
            return Vec::new();
        };
        let settings = app_dir.join(SETTINGS_FILE);
        let plugin = app_dir.join(PLUGIN_DIR);
        [
            ("--settings", settings.is_file().then_some(settings)),
            ("--plugin-dir", plugin.is_dir().then_some(plugin)),
        ]
        .into_iter()
        .filter_map(|(flag, path)| path.map(|p| [flag.to_string(), p.to_string_lossy().into_owned()]))
        .flatten()
        .collect()
    }

    pub fn run() -> i32 {
        let own_dir = env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_default();

        unsafe {
            SetConsoleCtrlHandler(Some(swallow_ctrl_event), 1);
        }

        match take_launch(&own_dir) {
            Launch::Shell => return run_shell(),
            Launch::Browser => return run_browser_placeholder(),
            Launch::Claude => {}
        }

        let Some(real) = find_real_claude(&own_dir) else {
            eprintln!("找不到 claude：請確認已安裝 Claude Code，且 claude 在 PATH 上");
            return EXIT_NOT_FOUND;
        };

        let args: Vec<String> = app_args(&own_dir)
            .into_iter()
            .chain(env::args().skip(1))
            .collect();
        // .cmd／.bat 不能直接當程序啟動，要交給 cmd。cmd /c 遇到兩對以上引號會吃掉頭尾的引號，
        // 所以整串再包一層引號（cmd 的標準寫法）；claude 路徑在 Program Files、設定檔路徑也可能有空白
        let mut command = if is_batch_file(&real) {
            let line = std::iter::once(real.to_string_lossy().into_owned())
                .chain(args.iter().cloned())
                .map(|arg| quote_for_cmd(&arg))
                .collect::<Vec<_>>()
                .join(" ");
            let mut c = Command::new(env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into()));
            c.arg("/d").arg("/c").raw_arg(format!("\"{line}\""));
            c
        } else {
            let mut c = Command::new(&real);
            c.args(&args);
            c
        };

        if let Some(port) = request_ide_port(&own_dir) {
            command.env(IDE_PORT_ENV, port.to_string());
        }

        if let Err(e) = command.status() {
            eprintln!("無法啟動 {}：{e}", real.display());
            return EXIT_NOT_FOUND;
        }
        // 是在我們開的 shell 裡打 claude 開的：結束就回到那個 shell，不要一層層疊新的 shell
        if env::var_os(IN_SHIM_SHELL_ENV).is_some() {
            return 0;
        }
        // Claude 結束了（按兩次 Ctrl+C、/exit）：留在終端機，不讓整個角色消失
        println!("{CLAUDE_EXITED_NOTE}");
        run_shell()
    }
}
