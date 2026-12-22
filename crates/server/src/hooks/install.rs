//! 安裝／移除 hook 與狀態列橋接，以及 hook 程式本身的放置：`claude/claudeHookInstaller.ts`、
//! `claude/statusLineInstaller.ts`、`claude/bundledScripts.ts`、`claudeUsageBridge.ts` 的 install／uninstall。
//! 遷移規則（Node → Rust）見 [`super`] 的模組說明，這裡是它的實作位置。
//!
//! 全部是 async：會讀寫使用者的檔案，實際的檔案操作放 `spawn_blocking`（設定檔讀寫有重試，不能卡住 tokio worker）。

use std::path::{Path, PathBuf};

use crate::core::paths::AppPaths;

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    /// settings.json 存在但讀不懂：拒絕改寫（訊息照 TS：`Couldn't parse ~/.claude/settings.json`）。
    #[error("Couldn't parse ~/.claude/settings.json")]
    Unparseable,
    /// 讀與寫之間一直被別人改（重試用完）。
    #[error("~/.claude/settings.json kept changing while Pixel Agents was updating it")]
    ConcurrentWrite,
    #[error("hooks in ~/.claude/settings.json is not an object — fix or remove it")]
    HooksNotObject,
    #[error("hooks.{0} in ~/.claude/settings.json is not an array — fix or remove it")]
    NonArrayEvent(String),
    /// 狀態列不是 command 形式、或被手動改過，不知道要還原成什麼。
    #[error("{0}")]
    StatusLineUntouchable(String),
    /// 工坊沒附帶 hook 程式，或複製失敗。設定檔沒有被改。
    #[error("hook 程式無法就位：{0}")]
    Binary(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy)]
pub struct HookInstall<'a> {
    pub paths: &'a AppPaths,
    /// 隨工坊附帶的 `pixel-agents-hook` 執行檔。
    pub binary_source: &'a Path,
}

/// 把 hook 程式放到 `~/.pixel-agents/hooks/`（內容相同就不動；Windows 上用改名避開「執行中不能覆寫」）。
/// 回傳安裝後的路徑。
pub async fn place_hook_binary(install: HookInstall<'_>) -> Result<PathBuf, InstallError> {
    let _ = install;
    todo!("hooks 區塊")
}

/// 安裝 12 個事件的 hook（先放程式、再改設定；同時清掉不在清單裡的事件上我們的舊項目）。
pub async fn install_hooks(install: HookInstall<'_>) -> Result<(), InstallError> {
    let _ = install;
    todo!("hooks 區塊")
}

/// 移除所有形式（Node 與 Rust）的我們的項目；讀不懂設定檔就拒絕。
pub async fn uninstall_hooks(paths: &AppPaths) -> Result<(), InstallError> {
    let _ = paths;
    todo!("hooks 區塊")
}

/// 設定檔裡有沒有任何我們的 hook（讀不懂當作沒有）。
pub async fn are_hooks_installed(paths: &AppPaths) -> bool {
    let _ = paths;
    todo!("hooks 區塊")
}

/// 用量條：把狀態列換成我們的指令（包住使用者原本的）。
pub async fn install_usage_bridge(install: HookInstall<'_>) -> Result<(), InstallError> {
    let _ = install;
    todo!("hooks 區塊")
}

/// 還原使用者原本的狀態列（沒有就刪掉 statusLine）。
pub async fn uninstall_usage_bridge(paths: &AppPaths) -> Result<(), InstallError> {
    let _ = paths;
    todo!("hooks 區塊")
}

pub async fn is_usage_bridge_installed(paths: &AppPaths) -> bool {
    let _ = paths;
    todo!("hooks 區塊")
}

/// 啟動時做的事的結果，給 http 區塊寫 log。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupHooks {
    Installed,
    /// 還沒同意：等有 token 的前端連上時詢問。
    AwaitingConsent,
    /// 使用者關掉了 hook。
    Disabled,
    Failed(String),
}

#[derive(Debug, Clone, Copy)]
pub struct StartupSync<'a> {
    pub paths: &'a AppPaths,
    /// None＝這個環境沒有 hook 程式（只做「移除指向不存在檔案的項目」）。
    pub binary_source: Option<&'a Path>,
}

/// cli.ts 啟動流程裡 hook 的部分＋遷移（見 [`super`] 的第 5 點）：讀 config.json 的同意與偏好（persistence 區塊）、
/// 「已經裝了但沒有同意紀錄」視為同意並記錄、需要時重新安裝（換掉 Node 指令）、狀態列是我們的就更新成 Rust 指令、
/// 移除指向不存在檔案的項目。
pub async fn sync_on_startup(sync: StartupSync<'_>) -> StartupHooks {
    let _ = sync;
    todo!("hooks 區塊")
}
