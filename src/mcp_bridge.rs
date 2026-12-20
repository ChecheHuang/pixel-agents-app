//! 讓 Claude Desktop 透過 MCP 跟小程式互通的「小程式端」：
//! - 頁面把 agent 名字（只存在頁面 localStorage）同步過來，寫成檔案給 pixel-agents-mcp 讀
//! - 選單「安裝到 Claude Desktop」：把 pixel-agents-mcp 寫進 Claude Desktop 的 mcpServers
//!
//! pixel-agents-mcp（src/bin/pixel-agents-mcp）也用 #[path] 引入這支，共用路徑與檔案格式。

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{json, Map, Value};

/// claude_desktop_config.json 的 mcpServers 裡我們那一項的名字
pub const MCP_SERVER_KEY: &str = "pixel-agents";

#[cfg(windows)]
const MCP_BIN_NAME: &str = "pixel-agents-mcp.exe";
#[cfg(not(windows))]
const MCP_BIN_NAME: &str = "pixel-agents-mcp";

const NAMES_FILE: &str = "agent-names.json";
const CLAUDE_CONFIG_FILE: &str = "claude_desktop_config.json";
// 頁面端名字上限是 20 字；這裡放寬一點只為擋異常資料
const MAX_NAMES: usize = 500;
const MAX_NAME_CHARS: usize = 100;

/// 跟 main.rs 的 platform::app_dir() 同一個資料夾；MCP bin 是另一個 crate，所以這裡自己算一份
#[cfg(windows)]
pub fn app_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("pixel-agents-app"))
}

#[cfg(not(windows))]
pub fn app_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support/pixel-agents-app"))
}

pub fn names_file() -> Option<PathBuf> {
    Some(app_dir()?.join(NAMES_FILE))
}

/// 讀頁面同步過來的名字（agentId → 名字）；檔案不在或壞掉就當作沒有名字，不影響其他功能
#[allow(dead_code)] // 只有 pixel-agents-mcp 用
pub fn read_names() -> BTreeMap<u64, String> {
    names_file()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| serde_json::from_value(value.get("names")?.clone()).ok())
        .unwrap_or_default()
}

/// Claude Desktop 的確認要出現在哪裡（設定面板的兩個勾選列）；小程式寫、MCP 讀
const DESKTOP_CONFIRM_FILE: &str = "desktop-confirm.json";

/// 右上角 toast 倒數秒數：預設、可調範圍。最短仍有 1 秒可以按「拒絕」，不提供關閉
pub const DEFAULT_VETO_SECS: u64 = 5;
pub const MIN_VETO_SECS: u64 = 1;
pub const MAX_VETO_SECS: u64 = 30;

/// 把任何秒數收進可調範圍（純計算）
pub fn clamp_veto_secs(secs: u64) -> u64 {
    secs.clamp(MIN_VETO_SECS, MAX_VETO_SECS)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DesktopConfirm {
    /// 工坊跳確認時也發系統通知（視窗不在前面時才看得到）
    pub notify: bool,
    /// 先在 Claude Desktop 的對話裡問（MCP elicitation），不支援或沒回應就退回工坊
    pub in_desktop: bool,
    /// 對其他 agent 送字、交接：不先問，改在右上角跳 toast，倒數內沒按「拒絕」才送
    pub is_send_toast: bool,
    /// 桌面工具與送字的 toast 倒數幾秒，時間內沒按「拒絕」就執行
    pub veto_secs: u64,
    /// 右上角的總開關：關著時所有 desktop_* 工具直接被擋下，不跳 toast
    pub is_desktop_enabled: bool,
}

impl Default for DesktopConfirm {
    fn default() -> Self {
        Self { notify: false, in_desktop: false, is_send_toast: false, veto_secs: DEFAULT_VETO_SECS, is_desktop_enabled: true }
    }
}

/// 讀不到或格式不對都當成預設值：只在工坊確認
pub fn read_desktop_confirm() -> DesktopConfirm {
    app_dir()
        .and_then(|dir| std::fs::read_to_string(dir.join(DESKTOP_CONFIRM_FILE)).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|saved| DesktopConfirm {
            notify: saved["notify"].as_bool().unwrap_or(false),
            in_desktop: saved["inDesktop"].as_bool().unwrap_or(false),
            is_send_toast: saved["sendToast"].as_bool().unwrap_or(false),
            veto_secs: clamp_veto_secs(saved["vetoSecs"].as_u64().unwrap_or(DEFAULT_VETO_SECS)),
            is_desktop_enabled: saved["desktopEnabled"].as_bool().unwrap_or(true),
        })
        .unwrap_or_default()
}

pub fn write_desktop_confirm(settings: DesktopConfirm) -> Result<(), String> {
    let dir = app_dir().ok_or("找不到小程式資料夾")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let text = json!({ "notify": settings.notify, "inDesktop": settings.in_desktop, "sendToast": settings.is_send_toast, "vetoSecs": clamp_veto_secs(settings.veto_secs), "desktopEnabled": settings.is_desktop_enabled }).to_string();
    write_atomically(&dir.join(DESKTOP_CONFIRM_FILE), &text)
}

fn sanitize_names(names: BTreeMap<u64, String>) -> BTreeMap<u64, String> {
    names
        .into_iter()
        .map(|(id, name)| (id, name.trim().chars().take(MAX_NAME_CHARS).collect::<String>()))
        .filter(|(_, name)| !name.is_empty())
        .take(MAX_NAMES)
        .collect()
}

/// 先寫暫存檔再改名，讀的一方不會讀到寫一半的檔案
fn write_atomically(path: &Path, content: &str) -> Result<(), String> {
    let parent = path.parent().ok_or("檔案路徑沒有上層資料夾")?;
    std::fs::create_dir_all(parent).map_err(|e| format!("建立資料夾 {} 失敗：{e}", parent.display()))?;
    // 暫存檔名每次不同：啟動時的更新執行緒與設定面板的指令可能同時寫同一個檔
    static WRITE_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let temp = path.with_extension(format!("tmp{}", WRITE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::write(&temp, content).map_err(|e| format!("寫入 {} 失敗：{e}", temp.display()))?;
    std::fs::rename(&temp, path).map_err(|e| format!("取代 {} 失敗：{e}", path.display()))
}

/// 頁面（src/mcp-bridge.js）呼叫：名字有變就整份送過來
#[tauri::command]
pub fn sync_agent_names(names: BTreeMap<u64, String>) -> Result<(), String> {
    let path = names_file().ok_or("找不到小程式資料夾")?;
    let content = json!({ "names": sanitize_names(names) }).to_string();
    write_atomically(&path, &content)
}

#[cfg(windows)]
fn claude_config_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Claude"))
}

#[cfg(not(windows))]
fn claude_config_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support/Claude"))
}

/// 找得到的 pixel-agents-mcp：exe 旁邊那份、啟動時從主程式解到 app 資料夾的那份（存在才填）
struct McpCandidates {
    is_embedded: bool,
    beside_exe: Option<PathBuf>,
    extracted: Option<PathBuf>,
}

/// 用哪一份（純計算）。有內嵌（Windows 正式版）就只用 app 資料夾解出來的那份：免安裝版常放在「下載」資料夾，
/// 內建瀏覽器的網站下載會自動存進那裡，exe 旁邊的同名檔案不能信（它會被寫進 Claude Desktop 的設定、由 Desktop 執行）。
/// 沒內嵌（開發版、Mac 的 .app/Contents/MacOS）才用 exe 旁邊建置產生的那份
fn choose_mcp_binary(McpCandidates { is_embedded, beside_exe, extracted }: McpCandidates) -> Option<PathBuf> {
    if is_embedded {
        return extracted;
    }
    beside_exe.or(extracted)
}

/// 這份程式是不是內嵌版（build.rs 在 PA_EMBED_DIR 有設時發出 pa_embedded；這個檔案也被 pixel-agents-mcp 引用，所以用 cfg 判斷而不是呼叫 embedded_helpers）
fn is_mcp_embedded() -> bool {
    cfg!(pa_embedded)
}

pub fn mcp_binary_path() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("找不到小程式執行檔：{e}"))?;
    let beside_exe = exe.parent().ok_or("找不到小程式所在資料夾")?.join(MCP_BIN_NAME);
    let candidates = McpCandidates {
        is_embedded: is_mcp_embedded(),
        beside_exe: Some(beside_exe.clone()).filter(|path| path.is_file()),
        extracted: app_dir().map(|dir| dir.join(MCP_BIN_NAME)).filter(|path| path.is_file()),
    };
    choose_mcp_binary(candidates).ok_or_else(|| format!("找不到 {}，請確認它跟小程式放在同一個資料夾", beside_exe.display()))
}

/// 只加／更新我們自己那一項，其他設定原封不動。就地修改而不是拿出來再放回去：
/// preserve_order 下 remove 會把最後一個 key 搬到空位，使用者的設定順序會被打亂
fn with_mcp_server(config: Value, command: &str) -> Result<Value, String> {
    let Value::Object(mut root) = config else {
        return Err("Claude Desktop 設定檔的最外層不是物件，為了不弄壞它，先不寫入".into());
    };
    let servers = root
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or("Claude Desktop 設定檔的 mcpServers 不是物件，為了不弄壞它，先不寫入")?;
    servers.insert(MCP_SERVER_KEY.into(), json!({ "command": command, "args": [] }));
    Ok(Value::Object(root))
}

fn read_config(path: &Path) -> Result<Option<String>, String> {
    if !path.exists() {
        return Ok(None);
    }
    std::fs::read_to_string(path)
        .map(Some)
        .map_err(|e| format!("讀不到 {}：{e}", path.display()))
}

fn backup_config(path: &Path) -> Result<PathBuf, String> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let backup = path.with_file_name(format!("{CLAUDE_CONFIG_FILE}.bak-{seconds}"));
    std::fs::copy(path, &backup).map_err(|e| format!("備份設定檔失敗：{e}"))?;
    Ok(backup)
}

/// 我們那一項在 Claude Desktop 設定裡的狀態：no-desktop（沒裝 Claude Desktop）、not-installed（還沒安裝）、
/// ok（已安裝而且路徑對）、stale（已安裝但指到舊的路徑，例如小程式搬了位置、換了版本）
fn classify(config: &Value, current_command: &str) -> &'static str {
    match config.pointer(&format!("/mcpServers/{MCP_SERVER_KEY}/command")).and_then(Value::as_str) {
        None => "not-installed",
        Some(command) if command == current_command => "ok",
        Some(_) => "stale",
    }
}

/// 設定面板顯示連線狀態用：{ state }，讀不到設定檔就當作沒裝
pub fn desktop_status() -> Value {
    let state = (|| -> Option<&'static str> {
        let dir = claude_config_dir().filter(|dir| dir.is_dir())?;
        let current = mcp_binary_path().ok()?;
        let current = current.to_str()?.to_string();
        let config = match read_config(&dir.join(CLAUDE_CONFIG_FILE)).ok()? {
            Some(text) if !text.trim().is_empty() => serde_json::from_str(&text).ok()?,
            _ => json!({}),
        };
        Some(classify(&config, &current))
    })()
    .unwrap_or("no-desktop");
    json!({ "state": state })
}

/// 啟動時：之前裝過、但路徑過期了就自動更新（沒裝過的不動，不替使用者主動安裝）。回傳有沒有更新
pub fn refresh_stale_install() -> bool {
    desktop_status()["state"] == "stale" && install_to_claude_desktop().is_ok()
}

/// 選單「安裝到 Claude Desktop」。回傳給使用者看的結果訊息
pub fn install_to_claude_desktop() -> Result<String, String> {
    let dir = claude_config_dir().ok_or("找不到使用者資料夾")?;
    if !dir.is_dir() {
        return Err(format!(
            "找不到 Claude Desktop 的設定資料夾（{}）。請先安裝並開過一次 Claude Desktop",
            dir.display()
        ));
    }
    let command = mcp_binary_path()?;
    let command = command.to_str().ok_or("小程式路徑含有無法處理的字元")?;
    let path = dir.join(CLAUDE_CONFIG_FILE);
    let original = read_config(&path)?;
    let config = match &original {
        None => json!({}),
        Some(text) if text.trim().is_empty() => json!({}),
        Some(text) => serde_json::from_str(text)
            .map_err(|e| format!("Claude Desktop 設定檔不是正確的 JSON（{e}），為了不弄壞它，先不寫入"))?,
    };
    let updated = with_mcp_server(config.clone(), command)?;
    if updated == config {
        return Ok("已經安裝過了，不需要再改。".into());
    }
    let text = serde_json::to_string_pretty(&updated).map_err(|e| e.to_string())?;
    let backup = original.map(|_| backup_config(&path)).transpose()?;
    write_atomically(&path, &text)?;
    let backup_note = backup
        .map(|backup| format!("\n原本的設定備份在：{}", backup.display()))
        .unwrap_or_default();
    Ok(format!(
        "已安裝到 Claude Desktop，請完全結束 Claude Desktop 再重新開啟才會載入。\n設定檔：{}{backup_note}",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn veto_secs_stay_within_range() {
        assert_eq!(clamp_veto_secs(0), MIN_VETO_SECS);
        assert_eq!(clamp_veto_secs(5), 5);
        assert_eq!(clamp_veto_secs(999), MAX_VETO_SECS);
        assert_eq!(DesktopConfirm::default().veto_secs, DEFAULT_VETO_SECS);
        // 沒設定過時電腦操作是開著的：不改變原本的行為
        assert!(DesktopConfirm::default().is_desktop_enabled);
    }

    #[test]
    fn embedded_build_never_uses_a_file_beside_the_exe() {
        let beside = Some(PathBuf::from(r"C:\Users\me\Downloads\pixel-agents-mcp.exe"));
        let extracted = Some(PathBuf::from(r"C:\Users\me\AppData\Local\pixel-agents-app\pixel-agents-mcp.exe"));
        // 內嵌版：旁邊有同名檔案也不用，只用自己解出來的那份
        assert_eq!(choose_mcp_binary(McpCandidates { is_embedded: true, beside_exe: beside.clone(), extracted: extracted.clone() }), extracted);
        // 內嵌版還沒解出來：找不到，不退回旁邊那份
        assert_eq!(choose_mcp_binary(McpCandidates { is_embedded: true, beside_exe: beside.clone(), extracted: None }), None);
        // 開發版／Mac：用旁邊建置產生的那份
        assert_eq!(choose_mcp_binary(McpCandidates { is_embedded: false, beside_exe: beside.clone(), extracted: extracted.clone() }), beside);
        assert_eq!(choose_mcp_binary(McpCandidates { is_embedded: false, beside_exe: None, extracted: extracted.clone() }), extracted);
    }

    #[test]
    fn classifies_install_state() {
        let installed = |command: &str| json!({ "mcpServers": { MCP_SERVER_KEY: { "command": command } } });
        assert_eq!(classify(&json!({}), "a"), "not-installed");
        assert_eq!(classify(&installed("a"), "a"), "ok");
        assert_eq!(classify(&installed("old"), "a"), "stale");
    }

    #[test]
    fn adds_server_and_keeps_others() {
        let config = json!({ "theme": "dark", "mcpServers": { "other": { "command": "x" } } });
        let updated = with_mcp_server(config, "C:/pa/pixel-agents-mcp.exe").unwrap();
        assert_eq!(updated["theme"], "dark");
        assert_eq!(updated["mcpServers"]["other"]["command"], "x");
        assert_eq!(updated["mcpServers"][MCP_SERVER_KEY]["command"], "C:/pa/pixel-agents-mcp.exe");
    }

    #[test]
    fn keeps_key_order() {
        let config = json!({ "a": 1, "mcpServers": {}, "z": 2 });
        let updated = with_mcp_server(config, "x").unwrap();
        let keys: Vec<&String> = updated.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["a", "mcpServers", "z"]);
    }

    #[test]
    fn rejects_unexpected_shapes() {
        assert!(with_mcp_server(json!([]), "x").is_err());
        assert!(with_mcp_server(json!({ "mcpServers": [] }), "x").is_err());
    }

    #[test]
    fn sanitizes_names() {
        let names = BTreeMap::from([(1, "  前端  ".to_string()), (2, "   ".to_string())]);
        assert_eq!(sanitize_names(names), BTreeMap::from([(1, "前端".to_string())]));
    }
}
