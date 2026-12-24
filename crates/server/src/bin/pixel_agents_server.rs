//! 獨立執行的 pixel-agents server：取代 `node dist/cli.js --port <n>`。
//!
//! 工坊本體不用它（工坊在自己的程序裡呼叫 `pixel_agents_server::http::start`）；它給
//! `scripts/server-conformance/run.mjs compare --server "<這支> --port {port} --dist-root <dist>"` 與手動測試用。
//!
//! 跟 `cli.js` 一樣的約定：家目錄從 `USERPROFILE`／`HOME` 來、主機資料夾是目前的工作資料夾、只聽 127.0.0.1、
//! 啟動後印出帶 token 的網址。Ctrl+C 時照 [`pixel_agents_server::http::RunningServer::shutdown`] 的順序關閉
//! （結束所有終端機、刪登記檔）。被強制結束（taskkill /F）時登記檔會留下，下一個 server 啟動時清掉。

use std::path::PathBuf;
use std::process::ExitCode;

use pixel_agents_server::core::paths::AppPaths;
use pixel_agents_server::http::cli::{parse_args, USAGE};
use pixel_agents_server::http::{start, ServerOptions};

/// 執行檔旁邊預設的前端位置（跟 npm 套件的 `dist/` 同樣的版面：`webview/`、`assets/`）。
const DEFAULT_DIST_DIR: &str = "dist";
/// 工坊附帶的 hook 程式（跟這支在同一個資料夾）。
const HOOK_BINARY_NAME: &str = if cfg!(windows) { "pixel-agents-hook.exe" } else { "pixel-agents-hook" };
const DEBUG_LOG_ENV: &str = "PIXEL_AGENTS_DEBUG_LOG";

fn main() -> ExitCode {
    pixel_agents_server::terminal::process::use_system_conpty();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&argv) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("[Pixel Agents] {error}");
            return ExitCode::FAILURE;
        }
    };
    if args.help {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let Some(paths) = AppPaths::from_env() else {
        eprintln!("[Pixel Agents] 找不到家目錄（USERPROFILE／HOME）。");
        return ExitCode::FAILURE;
    };
    let exe_dir = std::env::current_exe().ok().and_then(|exe| exe.parent().map(PathBuf::from));
    let dist_root = args.dist_root.or_else(|| exe_dir.as_ref().map(|dir| dir.join(DEFAULT_DIST_DIR))).unwrap_or_else(|| PathBuf::from(DEFAULT_DIST_DIR));
    let hook_binary_source = exe_dir.map(|dir| dir.join(HOOK_BINARY_NAME)).filter(|path| path.is_file());
    let host_directory = match std::env::current_dir() {
        Ok(dir) => dir,
        Err(error) => {
            eprintln!("[Pixel Agents] 讀不到目前的工作資料夾：{error}");
            return ExitCode::FAILURE;
        }
    };
    let options = ServerOptions {
        port: args.port.unwrap_or(0),
        paths,
        dist_root,
        host_directory,
        hook_binary_source,
        debug_log: std::env::var(DEBUG_LOG_ENV).ok().filter(|value| !value.is_empty()),
    };

    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("[Pixel Agents] 開不了 tokio runtime：{error}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(async move {
        let server = match start(options).await {
            Ok(server) => server,
            Err(error) => {
                eprintln!("Failed to start server: {error}");
                return ExitCode::FAILURE;
            }
        };
        println!("\n  Pixel Agents server running at http://127.0.0.1:{}/?token={}\n", server.port, server.token);
        if let Err(error) = tokio::signal::ctrl_c().await {
            eprintln!("[Pixel Agents] 等不了 Ctrl+C（{error}），直接關閉。");
        }
        println!("\nShutting down...");
        server.shutdown().await;
        ExitCode::SUCCESS
    })
}
