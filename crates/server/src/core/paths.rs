//! server 會碰到的所有固定位置（TS 散在各檔的 `path.join(os.homedir(), ...)`）。
//!
//! 集中成一個值、由啟動時傳入家目錄，原因：
//! - 單元測試與「隔離環境驗證」可以指向暫存資料夾，不會碰到使用者真正的 `~/.pixel-agents` 與 `~/.claude`；
//! - 各區塊不必自己讀環境變數（隱性輸入）。
//!
//! 檔名與 Node 版完全相同：工坊的 MCP（`src/bin/pixel-agents-mcp/office.rs`）與 hook 程式會讀這些檔案，
//! 從 Node 版升級的使用者也要讀得到原本的設定與版面。

use std::path::{Path, PathBuf};

use super::constants::{
    CHARACTER_PROFILES_FILE_NAME, CONFIG_FILE_NAME, CONVERSATIONS_FILE_NAME, LAYOUT_FILE_NAME, PIXEL_AGENTS_DIR,
    SERVERS_DIR, SERVER_JSON_NAME, STANDALONE_TOKEN_FILE_NAME, USAGE_LIMITS_FILE_NAME, WARDROBE_ITEMS_FILE_NAME,
};

/// Node 版 standalone 模式的 state 檔命名空間（`FileStateAdapter({ namespace: 'standalone' })`）。
const STATE_NAMESPACE: &str = "standalone";
const HOOKS_DIR_NAME: &str = "hooks";
const CLAUDE_DIR_NAME: &str = ".claude";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    home: PathBuf,
}

impl AppPaths {
    pub fn new(home: PathBuf) -> Self {
        Self { home }
    }

    /// 真正的家目錄（`std::env::home_dir`，Windows 是 USERPROFILE）。找不到時回 None，讓呼叫端決定要不要中止。
    pub fn from_env() -> Option<Self> {
        std::env::home_dir().map(Self::new)
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    // ── ~/.pixel-agents ──

    pub fn pixel_agents_dir(&self) -> PathBuf {
        self.home.join(PIXEL_AGENTS_DIR)
    }

    pub fn standalone_token_file(&self) -> PathBuf {
        self.pixel_agents_dir().join(STANDALONE_TOKEN_FILE_NAME)
    }

    /// 舊式的單一伺服器紀錄（hook 程式找不到 servers/ 時的後備）。
    pub fn server_json(&self) -> PathBuf {
        self.pixel_agents_dir().join(SERVER_JSON_NAME)
    }

    pub fn servers_dir(&self) -> PathBuf {
        self.pixel_agents_dir().join(SERVERS_DIR)
    }

    /// hook 程式與狀態列程式安裝的位置（跟工坊執行檔在哪無關，見 hooks 區塊說明）。
    pub fn hooks_dir(&self) -> PathBuf {
        self.pixel_agents_dir().join(HOOKS_DIR_NAME)
    }

    pub fn config_file(&self) -> PathBuf {
        self.pixel_agents_dir().join(CONFIG_FILE_NAME)
    }

    /// agent、座位、卡片順序（`standalone-state.json`）。
    pub fn state_file(&self) -> PathBuf {
        self.pixel_agents_dir().join(format!("{STATE_NAMESPACE}-state.json"))
    }

    pub fn layout_file(&self) -> PathBuf {
        self.pixel_agents_dir().join(LAYOUT_FILE_NAME)
    }

    pub fn usage_limits_file(&self) -> PathBuf {
        self.pixel_agents_dir().join(USAGE_LIMITS_FILE_NAME)
    }

    pub fn character_profiles_file(&self) -> PathBuf {
        self.pixel_agents_dir().join(CHARACTER_PROFILES_FILE_NAME)
    }

    pub fn wardrobe_items_file(&self) -> PathBuf {
        self.pixel_agents_dir().join(WARDROBE_ITEMS_FILE_NAME)
    }

    pub fn conversations_file(&self) -> PathBuf {
        self.pixel_agents_dir().join(CONVERSATIONS_FILE_NAME)
    }

    // ── ~/.claude ──

    pub fn claude_dir(&self) -> PathBuf {
        self.home.join(CLAUDE_DIR_NAME)
    }

    pub fn claude_settings_file(&self) -> PathBuf {
        self.claude_dir().join("settings.json")
    }

    pub fn claude_projects_dir(&self) -> PathBuf {
        self.claude_dir().join("projects")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_match_the_node_server() {
        let paths = AppPaths::new(PathBuf::from("/home/u"));
        let tail = |p: PathBuf| p.strip_prefix("/home/u").map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        assert_eq!(tail(paths.standalone_token_file()), ".pixel-agents/standalone-token");
        assert_eq!(tail(paths.server_json()), ".pixel-agents/server.json");
        assert_eq!(tail(paths.servers_dir()), ".pixel-agents/servers");
        assert_eq!(tail(paths.state_file()), ".pixel-agents/standalone-state.json");
        assert_eq!(tail(paths.claude_settings_file()), ".claude/settings.json");
        assert_eq!(tail(paths.claude_projects_dir()), ".claude/projects");
    }
}
