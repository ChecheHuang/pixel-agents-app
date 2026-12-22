//! 第一次安裝 hook 前的同意詢問：`providers/hook/consentGate.ts`（純判斷）＋`consentExecutor.ts`（執行回答）。
//!
//! 回答一次只處理一個（TS 用一條 promise 佇列）：這裡用一把 `tokio::sync::Mutex<()>` 包住 [`apply_consent_choice`]
//! 的整段。安裝狀態在處理那一刻重新讀（不是收到訊息時的），讀不到設定檔就當作「沒裝」（只走不碰檔案的分支）。
//! 照 TS 搬並把 `__tests__/consent*.test.ts` 一起搬。

use crate::core::messages::ServerMessage;
use crate::core::provider::HookProvider;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConsentGateState {
    /// 設定檔裡現在有沒有我們的 hook。
    pub installed: bool,
    /// 使用者的 hook 偏好（預設開；只有拒絕或在設定裡關掉後才是 false）。
    pub hooks_enabled: bool,
    /// 是否已經回答過（config.json 的 hooksConsent 有 granted 或 declined）。
    pub consent_answered: bool,
    /// 這條連線的回答能不能被採用（有 token 的連線）；不能的話連問都不問。
    pub privileged: bool,
}

/// 要不要對這條連線送 `hooksConsentRequest`（webviewReady 時）。
pub fn hooks_consent_request(state: ConsentGateState, provider: &dyn HookProvider) -> Option<ServerMessage> {
    let _ = (state, provider);
    todo!("hooks 區塊")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsentRecord {
    Granted,
    Declined,
    Unanswered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsentAction {
    Install,
    PersistOff,
    Disable,
    Revert,
    RevertDecline,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConsentRevisionState {
    pub installed: bool,
    pub consent: ConsentRecord,
}

/// 回答（`install`／`never`／`notNow`，其他值都是 None）→ 要做的事。
pub fn consent_action_for(choice: &serde_json::Value, state: ConsentRevisionState) -> ConsentAction {
    let _ = (choice, state);
    todo!("hooks 區塊")
}

/// 回答的副作用，由 client 區塊提供（跟設定頁的開關走同一條路）。每個方法自己回報失敗、不回傳錯誤，
/// 只有 `are_hooks_installed` 會失敗（讀不了設定檔），由呼叫處決定往哪邊 fail closed。
#[allow(async_fn_in_trait)] // 只在本 crate 內使用，不需要 Send 的 future 限制
pub trait ConsentEffects {
    /// 設定頁「開」的完整流程：安裝 → 寫偏好 → 回報狀態。
    async fn enable_hooks(&self);
    /// 設定頁「關」的完整流程。
    async fn disable_hooks(&self);
    /// 只移除，不動偏好。
    async fn uninstall_hooks(&self);
    async fn are_hooks_installed(&self) -> std::io::Result<bool>;
    /// 同步 World 裡的 `hooks_enabled`（transcript 區塊的設定）成關閉。
    fn sync_hooks_preference_off(&self);
    async fn report_hooks_status(&self);
}

pub struct ConsentChoice<'a, E: ConsentEffects> {
    pub provider_id: &'a str,
    pub choice: &'a serde_json::Value,
    pub effects: &'a E,
}

/// 處理一個 `hooksConsentResponse`（排在前一個之後）。
pub async fn apply_consent_choice<E: ConsentEffects>(request: ConsentChoice<'_, E>) {
    let _ = request;
    todo!("hooks 區塊")
}
