//! 啟動與關閉時碰的兩種小檔：伺服器 token、hook 程式找 server 用的登記檔（`server.ts` 的 start／stop）。
//! 讀寫本身在 `core::token`、`core::registry`（同步 I/O）；這裡只把它們放進 `spawn_blocking`，並決定失敗時怎麼辦。

use std::io;
use std::sync::Arc;

use crate::core::paths::AppPaths;
use crate::core::registry::{delete_own_registry, read_registry, standalone_server_config, write_registry, NewServerConfig, RegistryRead, ServerConfig};
use crate::core::token::load_or_create_standalone_token;

/// tokio 的 blocking 工作 panic 了：只有程式寫錯才會發生，當成 I/O 錯誤往上報。
fn joined<T>(result: Result<T, tokio::task::JoinError>) -> io::Result<T> {
    result.map_err(io::Error::other)
}

/// 讀或建立 `~/.pixel-agents/standalone-token`。寫不進去時 core 已經記 log、改用這次執行專用的 token。
pub async fn load_token(paths: Arc<AppPaths>) -> io::Result<String> {
    let loaded = joined(tokio::task::spawn_blocking(move || load_or_create_standalone_token(&paths)).await)?;
    Ok(loaded.token)
}

#[derive(Debug, Clone)]
pub struct Announce {
    pub paths: Arc<AppPaths>,
    pub port: u16,
    pub token: String,
    /// `PIXEL_AGENTS_DEBUG_LOG`：轉交給 hook 程式（環境變數不一定傳得到 Claude 開的程序）。
    pub debug_log: Option<String>,
    pub started_at: u64,
}

/// 綁好埠之後：先清掉程序已經結束的登記（當掉的 server 留下的檔不該讓 hook 程式白送），再寫自己的
/// `server.json`＋`servers/<pid>-<port>.json`。寫不進去只記 log：server 照樣能用，只是 hook 事件送不進來
/// （TS 也是記 log 繼續）。
pub async fn announce(request: Announce) -> io::Result<ServerConfig> {
    joined(
        tokio::task::spawn_blocking(move || {
            read_registry(&request.paths, RegistryRead::Prune);
            let config = standalone_server_config(NewServerConfig {
                port: request.port,
                pid: std::process::id(),
                token: request.token,
                started_at: request.started_at,
                debug_log: request.debug_log,
            });
            if let Err(error) = write_registry(&request.paths, &config) {
                eprintln!("[Pixel Agents] 寫不進伺服器登記檔（hook 事件會找不到這個 server）：{error}");
            }
            config
        })
        .await,
    )
}

/// 關閉時刪掉自己的登記（server.json 只在仍指向自己時才刪）。
pub async fn withdraw(paths: Arc<AppPaths>, config: ServerConfig) -> io::Result<()> {
    joined(tokio::task::spawn_blocking(move || delete_own_registry(&paths, &config)).await)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn announce_prunes_dead_entries_and_withdraw_removes_ours() {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let paths = Arc::new(AppPaths::new(home.path().to_path_buf()));
        std::fs::create_dir_all(paths.servers_dir()).expect("建資料夾");
        // 一個不可能活著的 pid（u32::MAX）留下的登記。
        let dead = standalone_server_config(NewServerConfig { port: 4000, pid: u32::MAX, token: "t".repeat(20), started_at: 1, debug_log: None });
        let dead_file = paths.servers_dir().join(format!("{}-4000.json", u32::MAX));
        std::fs::write(&dead_file, serde_json::to_string(&dead).expect("序列化")).expect("寫檔");

        let token = load_token(Arc::clone(&paths)).await.expect("token");
        let config = announce(Announce { paths: Arc::clone(&paths), port: 4321, token: token.clone(), debug_log: None, started_at: 7 })
            .await
            .expect("登記");
        assert_eq!(config.token, token);
        assert!(!dead_file.exists(), "死掉的登記要被清掉");
        let ours = paths.servers_dir().join(format!("{}-4321.json", std::process::id()));
        assert!(ours.exists());
        assert!(paths.server_json().exists());

        withdraw(Arc::clone(&paths), config).await.expect("刪登記");
        assert!(!ours.exists());
        assert!(!paths.server_json().exists());
    }

    #[tokio::test]
    async fn token_survives_restarts() {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let paths = Arc::new(AppPaths::new(home.path().to_path_buf()));
        let first = load_token(Arc::clone(&paths)).await.expect("token");
        let second = load_token(Arc::clone(&paths)).await.expect("token");
        assert_eq!(first, second);
        let text = std::fs::read_to_string(paths.standalone_token_file()).expect("讀檔");
        assert_eq!(text, format!("{first}\n"));
    }
}
