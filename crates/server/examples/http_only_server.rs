//! 只有 http 區塊的 server：其他區塊還是 `todo!()` 的時候，用來對 conformance 的 `http`、`startup-files` 情境
//! 驗證這個區塊自己的部分（token、登記檔、靜態檔、`/api/*` 的狀態碼、`/ws` 的握手）。
//!
//! hook／用量事件收下就丟、`/ws` 不回任何訊息（沒有 client 區塊），也沒有 `/terminal`。各區塊接起來之後，
//! 用 `pixel-agents-server` 執行檔跑全部情境，這個範例就可以刪掉。
//!
//! ```text
//! cargo build -p pixel-agents-server --example http_only_server
//! node scripts/server-conformance/run.mjs compare --only http,startup-files ^
//!   --server '["<target>/debug/examples/http_only_server.exe","--port","{port}","--dist-root","<pixel-agents>/dist"]'
//! ```

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use pixel_agents_server::core::paths::AppPaths;
use pixel_agents_server::core::store::{Access, ClientChannel};
use pixel_agents_server::core::world::WorldStopped;
use pixel_agents_server::hooks::IncomingHookEvent;
use pixel_agents_server::http::api::{ApiDeps, ApiSink, UsageReportPost};
use pixel_agents_server::http::cli::{parse_args, USAGE};
use pixel_agents_server::http::registration::{announce, load_token, withdraw, Announce};
use pixel_agents_server::http::static_files::StaticSite;
use pixel_agents_server::http::ws::{WsBackend, WsDeps};
use pixel_agents_server::http::{bind_loopback, build_router, now_ms, serve, static_dir, RouterParts};
use serde_json::Value;

/// 事件收下就丟（沒有 hooks、persistence 區塊）。
struct DiscardSink;

impl ApiSink for DiscardSink {
    fn hook_event(&self, _incoming: IncomingHookEvent) -> Result<(), WorldStopped> {
        Ok(())
    }

    fn usage_report(&self, _report: UsageReportPost) -> Result<(), WorldStopped> {
        Ok(())
    }
}

/// 接受連線、不回任何訊息（沒有 client 區塊）。連線的 channel 留在連線身上，直到斷線。
struct SilentBackend;

impl WsBackend for SilentBackend {
    type Connection = ClientChannel;

    async fn connect(&self, channel: ClientChannel, _access: Access) -> Result<ClientChannel, WorldStopped> {
        Ok(channel)
    }

    async fn handle_message(&self, _connection: &ClientChannel, _message: Value) {}

    fn disconnect(&self, _connection: ClientChannel) {}
}

#[tokio::main]
async fn main() -> ExitCode {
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
    let Some(paths) = AppPaths::from_env().map(Arc::new) else {
        eprintln!("[Pixel Agents] 找不到家目錄（USERPROFILE／HOME）。");
        return ExitCode::FAILURE;
    };
    let dist_root = args.dist_root.unwrap_or_else(|| PathBuf::from("dist"));
    let started = Instant::now();
    let started_at = now_ms();

    let token = match load_token(Arc::clone(&paths)).await {
        Ok(token) => token,
        Err(error) => {
            eprintln!("[Pixel Agents] token：{error}");
            return ExitCode::FAILURE;
        }
    };
    let listener = match bind_loopback(args.port.unwrap_or(0)).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("[Pixel Agents] {error}");
            return ExitCode::FAILURE;
        }
    };
    let port = match listener.local_addr() {
        Ok(address) => address.port(),
        Err(error) => {
            eprintln!("[Pixel Agents] {error}");
            return ExitCode::FAILURE;
        }
    };

    let (shutdown, signal) = tokio::sync::watch::channel(false);
    let token_text: Arc<str> = Arc::from(token.as_str());
    let site = StaticSite::new(static_dir(&dist_root));
    let router = build_router(
        RouterParts {
            api: ApiDeps { token: Arc::clone(&token_text), sink: Arc::new(DiscardSink), site: site.clone(), started },
            ws: WsDeps { token: token_text, backend: Arc::new(SilentBackend), shutdown: signal.clone(), site },
        },
        axum::Router::new(),
    );
    let serving = serve(listener, router, signal);
    let registry = match announce(Announce { paths: Arc::clone(&paths), port, token: token.clone(), debug_log: None, started_at }).await {
        Ok(registry) => registry,
        Err(error) => {
            eprintln!("[Pixel Agents] 登記檔：{error}");
            return ExitCode::FAILURE;
        }
    };
    println!("\n  Pixel Agents (http only) running at http://127.0.0.1:{port}/?token={token}\n");

    if let Err(error) = tokio::signal::ctrl_c().await {
        eprintln!("[Pixel Agents] 等不了 Ctrl+C（{error}），直接關閉。");
    }
    shutdown.send_replace(true);
    match serving.await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => eprintln!("[Pixel Agents] HTTP 服務結束時出錯：{error}"),
        Err(error) => eprintln!("[Pixel Agents] HTTP 服務的工作異常結束：{error}"),
    }
    if let Err(error) = withdraw(paths, registry).await {
        eprintln!("[Pixel Agents] 刪不掉登記檔：{error}");
    }
    ExitCode::SUCCESS
}
