//! 第一次安裝 hook 前的同意詢問：`providers/hook/consentGate.ts`（純判斷）＋`consentExecutor.ts`（執行回答）。
//!
//! 回答一次只處理一個（TS 用一條 promise 佇列）：這裡用一把 `tokio::sync::Mutex<()>` 包住 [`apply_consent_choice`]
//! 的整段。安裝狀態在處理那一刻重新讀（不是收到訊息時的），讀不到設定檔就當作「沒裝」（只走不碰檔案的分支）。
//! 照 TS 搬並把 `__tests__/consentGate.test.ts` 與 `consentFlow.test.ts` 的執行順序一起搬。

use serde_json::Value;

use crate::core::messages::ServerMessage;
use crate::core::paths::AppPaths;
use crate::core::provider::HookProvider;
use crate::persistence::config::{self as config, HooksConsent, ProviderKey};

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
/// 每個條件都是「問了就錯」：已經裝了、已經回答過、偏好關著、回答會被丟掉。四個都各自檢查，
/// 手改 config 也救不回已經退休的詢問。
pub fn hooks_consent_request(state: ConsentGateState, provider: &dyn HookProvider) -> Option<ServerMessage> {
    if state.installed || state.consent_answered || !state.hooks_enabled || !state.privileged {
        return None;
    }
    let copy = provider.consent_disclosure();
    Some(ServerMessage::HooksConsentRequest { provider_id: provider.id().to_owned(), headline: copy.headline, disclosure: copy.disclosure })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsentRecord {
    Granted,
    Declined,
    Unanswered,
}

impl From<HooksConsent> for ConsentRecord {
    fn from(consent: HooksConsent) -> Self {
        match consent {
            HooksConsent::Granted => Self::Granted,
            HooksConsent::Declined => Self::Declined,
            HooksConsent::Unanswered => Self::Unanswered,
        }
    }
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
/// 只認完全相同的字串（fail closed）：截斷的內容、亂送的值都落到不寫檔的分支。
/// 回答可以修改（簡介可以退回上一步重答），所以「之後再說」要撤銷前一個回答留下的東西。
pub fn consent_action_for(choice: &Value, state: ConsentRevisionState) -> ConsentAction {
    match choice.as_str() {
        Some("install") => ConsentAction::Install,
        Some("never") if state.installed => ConsentAction::Disable,
        Some("never") => ConsentAction::PersistOff,
        Some("notNow") if state.consent == ConsentRecord::Declined => ConsentAction::RevertDecline,
        Some("notNow") if state.installed || state.consent == ConsentRecord::Granted => ConsentAction::Revert,
        _ => ConsentAction::None,
    }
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
    /// config.json 在哪（同意紀錄存在那裡）。
    pub paths: &'a AppPaths,
    pub provider_id: &'a str,
    pub choice: &'a Value,
    pub effects: &'a E,
}

/// 整個程序共用一條佇列（所有提供者共用同一個 config.json）。
static CONSENT_QUEUE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// 處理一個 `hooksConsentResponse`（排在前一個之後）。
pub async fn apply_consent_choice<E: ConsentEffects>(request: ConsentChoice<'_, E>) {
    let _turn = CONSENT_QUEUE.lock().await;
    let ledger = ConfigLedger { key: ProviderKey { paths: request.paths, provider_id: request.provider_id } };
    run_consent_choice(RunChoice { ledger: &ledger, choice: request.choice, effects: request.effects }).await;
}

/// 同意紀錄的讀寫（config.json）；抽成 trait 讓測試不碰檔案。
trait ConsentLedger {
    fn consent(&self) -> ConsentRecord;
    /// 同一次寫入：declined＋偏好關。
    fn record_decline(&self) -> std::io::Result<()>;
    /// 只刪同意紀錄。
    fn clear_consent(&self) -> std::io::Result<()>;
    /// 同意紀錄與偏好一起刪（回到「從沒回答過」）。
    fn clear_answer(&self) -> std::io::Result<()>;
}

struct ConfigLedger<'a> {
    key: ProviderKey<'a>,
}

impl ConsentLedger for ConfigLedger<'_> {
    fn consent(&self) -> ConsentRecord {
        config::hooks_consent(self.key).into()
    }
    fn record_decline(&self) -> std::io::Result<()> {
        config::record_hooks_decline(self.key)
    }
    fn clear_consent(&self) -> std::io::Result<()> {
        config::clear_hooks_consent(self.key)
    }
    fn clear_answer(&self) -> std::io::Result<()> {
        config::clear_hooks_answer(self.key)
    }
}

/// config.json 寫不進去：TS 是丟例外給佇列的 catch 印出來；這裡一樣印出來，佇列繼續（回答是送出即忘，沒人能收錯誤）。
fn report_write(result: std::io::Result<()>) {
    if let Err(error) = result {
        eprintln!("[Pixel Agents] Consent action failed: {error}");
    }
}

/// 移除之後再讀一次：讀不到當作「還在」（不在沒確認的情況下清掉紀錄）。
async fn still_installed(effects: &impl ConsentEffects) -> bool {
    effects.are_hooks_installed().await.unwrap_or(true)
}

struct RunChoice<'a, L: ConsentLedger, E: ConsentEffects> {
    ledger: &'a L,
    choice: &'a Value,
    effects: &'a E,
}

async fn run_consent_choice<L: ConsentLedger, E: ConsentEffects>(run: RunChoice<'_, L, E>) {
    let RunChoice { ledger, choice, effects } = run;
    // fail closed：讀不了設定檔就當作沒裝，每個回答都只走不碰檔案的分支；絕不靠猜去移除。
    let installed = effects.are_hooks_installed().await.unwrap_or(false);
    let consent = ledger.consent();
    match consent_action_for(choice, ConsentRevisionState { installed, consent }) {
        // 按「安裝」就是同意，跟設定頁的開關走同一條路（同意 → 安裝 → 確認裝上了才寫偏好）。
        ConsentAction::Install => effects.enable_hooks().await,
        ConsentAction::Disable => {
            // 已經裝了再選「不要」：完整的關閉流程，確認真的移除了才記下拒絕（不然 hook 還在跑卻不再問）。
            effects.disable_hooks().await;
            if !still_installed(effects).await {
                report_write(ledger.record_decline());
            }
        }
        ConsentAction::Revert => {
            // 「之後再說」撤回允許：清掉同意紀錄、偏好不動（允許從沒寫過偏好）。
            if installed {
                effects.uninstall_hooks().await;
                if !still_installed(effects).await {
                    report_write(ledger.clear_consent());
                }
                eprintln!("[Pixel Agents] Hook install undone — you will be asked again next time.");
            } else {
                // 磁碟上沒東西：只剩一個安裝失敗的允許紀錄，無條件清掉。
                report_write(ledger.clear_consent());
                eprintln!("[Pixel Agents] Hook approval withdrawn — you will be asked again next time.");
            }
            effects.report_hooks_status().await;
        }
        ConsentAction::RevertDecline => {
            // 撤回拒絕：偏好的「關」是拒絕自己寫的，一起刪掉（不寫 true，那會被當成回答過）。
            // 拒絕卻還裝著（之前移除失敗）就先移除；確認不了就保留拒絕。
            if installed {
                effects.uninstall_hooks().await;
                if still_installed(effects).await {
                    effects.report_hooks_status().await;
                    return;
                }
            }
            report_write(ledger.clear_answer());
            eprintln!("[Pixel Agents] Hook decline withdrawn — you will be asked again next time.");
            effects.report_hooks_status().await;
        }
        ConsentAction::PersistOff => {
            // 沒裝：記下拒絕並關掉偏好，不碰 Claude 的設定檔（拒絕不該因為設定檔壞掉而報錯）。
            report_write(ledger.record_decline());
            effects.sync_hooks_preference_off();
            eprintln!("[Pixel Agents] Hooks disabled. Re-enable them any time in the UI settings.");
            effects.report_hooks_status().await;
        }
        ConsentAction::None => {
            eprintln!("[Pixel Agents] Skipping hook install for this run — you will be asked again next time.");
        }
    }
}

#[cfg(test)]
mod tests;
