//! 設定頁的 hook 開關、第一次的同意詢問、用量條開關（`applyHooksPreference`、`standaloneConsentEffects`、
//! `setUsageBridgeEnabled`，以及 cli.ts 的 `onSetHooksEnabled`）。
//!
//! 規則（照 TS）：
//! - **偏好只在安裝／移除做完、而且磁碟上的結果跟要求一致時才寫**。先寫偏好會害使用者卡住：移除失敗時 hook 還在跑，
//!   存著的「關」卻讓下次啟動整個跳過同意與安裝。
//! - 一律回報**實際的**安裝狀態（開關表達的是意圖，不是結果；設定檔讀不懂時安裝會拒絕）。
//! - 檔案讀寫：安裝／移除是 hooks 區塊的 async 函式（自己用 spawn_blocking）；config.json 的小量讀寫在 World 上做。
//! - 失敗只記 log、不回傳錯誤（TS 的 never-reject 約定），畫面靠接著送的 hooksStatus 回到事實。

use std::sync::Arc;

use serde_json::Value;

use crate::core::context::ServerContext;
use crate::core::messages::ServerMessage;
use crate::core::provider::HookProvider;
use crate::core::store::ClientChannel;
use crate::core::world::WorldStopped;
use crate::hooks::consent::{apply_consent_choice, ConsentChoice, ConsentEffects};
use crate::hooks::install::{self, HookInstall, InstallError};
use crate::persistence::config::{self, ProviderKey};
use crate::persistence::usage_limits::{usage_bridge_status_message, BridgeStatus};

use super::burst::Outgoing;

/// 這個環境沒有附帶 hook 程式時，用量條安裝的錯誤訊息（TS：`This server cannot install the usage bridge.`）。
const CANNOT_INSTALL_USAGE_BRIDGE: &str = "This server cannot install the usage bridge.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HooksToggle {
    pub provider_id: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ConsentAnswer {
    pub provider_id: String,
    pub choice: Value,
}

/// 設定頁的 hook 開關。不認得的提供者 id 丟掉（id 是前端照抄回來的，不是它決定的）。
pub(crate) async fn set_hooks_enabled(ctx: &Arc<ServerContext>, channel: &ClientChannel, toggle: HooksToggle) -> Result<(), WorldStopped> {
    let Some(provider) = crate::hooks::provider_by_id(&toggle.provider_id) else { return Ok(()) };
    apply_hooks_preference(&HookTarget { ctx, channel, provider }, toggle.enabled).await
}

/// 同意對話框的回答（安裝／不要／之後再說）。規則與「一次只處理一個回答」在 hooks 區塊的 `apply_consent_choice`；
/// 這裡只提供副作用（跟設定頁的開關走同一條路）。
pub(crate) async fn answer_consent(ctx: &Arc<ServerContext>, channel: &ClientChannel, answer: ConsentAnswer) -> Result<(), WorldStopped> {
    let Some(provider) = crate::hooks::provider_by_id(&answer.provider_id) else { return Ok(()) };
    let target = HookTarget { ctx, channel, provider };
    apply_consent_choice(ConsentChoice { paths: &ctx.paths, provider_id: target.provider.id(), choice: &answer.choice, effects: &target }).await;
    Ok(())
}

/// 用量條開關：按下確認（對話框裡顯示了說明）就是同意。結果每個辦公室都知道；失敗只告訴按的人（帶原因）。
pub(crate) async fn set_usage_bridge(ctx: &Arc<ServerContext>, channel: &ClientChannel, toggle: HooksToggle) -> Result<(), WorldStopped> {
    let Some(provider) = crate::hooks::provider_by_id(&toggle.provider_id) else { return Ok(()) };
    if provider.usage_report_parser().is_none() {
        return Ok(());
    }
    let error = usage_bridge_side_effect(ctx, toggle.enabled).await.err();
    if let Some(reason) = &error {
        eprintln!("[Pixel Agents] {reason}");
    }
    let installed = install::is_usage_bridge_installed(&ctx.paths).await;
    let status = usage_bridge_status_message(BridgeStatus { provider: &*provider, installed, error: error.as_deref() });
    let channel = channel.clone();
    let failed = error.is_some();
    ctx.runtime
        .call(move |world| {
            if failed {
                Outgoing::Message(status).send(&channel);
            } else {
                world.store.broadcast(status);
            }
        })
        .await
}

async fn usage_bridge_side_effect(ctx: &ServerContext, enabled: bool) -> Result<(), String> {
    if !enabled {
        return install::uninstall_usage_bridge(&ctx.paths).await.map_err(|error| error.to_string());
    }
    let binary = ctx.hook_binary_source.as_deref().ok_or_else(|| CANNOT_INSTALL_USAGE_BRIDGE.to_owned())?;
    install::install_usage_bridge(HookInstall { paths: &ctx.paths, binary_source: binary }).await.map_err(|error| error.to_string())
}

/// 一次開關或回答要用到的東西。
struct HookTarget<'a> {
    ctx: &'a Arc<ServerContext>,
    channel: &'a ClientChannel,
    provider: Arc<dyn HookProvider>,
}

impl HookTarget<'_> {
    fn provider_key_job<R: Send + 'static>(
        &self,
        job: impl FnOnce(ProviderKey<'_>) -> R + Send + 'static,
    ) -> impl std::future::Future<Output = Result<R, WorldStopped>> + '_ {
        let provider_id = self.provider.id().to_owned();
        self.ctx.runtime.call(move |world| job(ProviderKey { paths: &world.paths, provider_id: &provider_id }))
    }

    /// cli.ts 的 `onSetHooksEnabled`：開＝記下同意（設定頁的開關本身就是同意）→ 放 hook 程式 → 改設定檔；關＝移除。
    async fn install_side_effect(&self, enabled: bool) {
        if !enabled {
            self.uninstall_side_effect().await;
            return;
        }
        match self.provider_key_job(|key| config::grant_hooks_consent(key)).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => eprintln!("[Pixel Agents] 記錄 hook 同意失敗：{error}"),
            Err(stopped) => return eprintln!("[Pixel Agents] {stopped}"),
        }
        let Some(binary) = self.ctx.hook_binary_source.as_deref() else {
            // 程式放不上去就不改設定檔：設定檔裡不能出現指向不存在檔案的 hook。
            return eprintln!("[Pixel Agents] 這個環境沒有附帶 hook 程式，無法安裝 hook（user toggle）");
        };
        match install::install_hooks(HookInstall { paths: &self.ctx.paths, binary_source: binary }).await {
            Ok(()) => eprintln!("[Pixel Agents] Hooks installed (user toggle)"),
            Err(error) => eprintln!("[Pixel Agents] {error}"),
        }
    }

    async fn uninstall_side_effect(&self) {
        let result: Result<(), InstallError> = install::uninstall_hooks(&self.ctx.paths).await;
        match result {
            Ok(()) => eprintln!("[Pixel Agents] Hooks uninstalled (user toggle)"),
            Err(error) => eprintln!("[Pixel Agents] {error}"),
        }
    }

    async fn send_status(&self, installed: bool) {
        let message = ServerMessage::HooksStatus { provider_id: self.provider.id().to_owned(), installed };
        Outgoing::Message(message).send(self.channel);
    }
}

/// 做安裝／移除 → 讀回實際狀態 → 一致才寫偏好（並同步掃描器的開關）→ 回報實際狀態。
async fn apply_hooks_preference(target: &HookTarget<'_>, enabled: bool) -> Result<(), WorldStopped> {
    target.install_side_effect(enabled).await;
    let installed = install::are_hooks_installed(&target.ctx.paths).await;
    if installed == enabled {
        let provider_id = target.provider.id().to_owned();
        let follows_claude_scanners = provider_id == target.ctx.provider.id();
        target
            .ctx
            .runtime
            .call(move |world| {
                let key = ProviderKey { paths: &world.paths, provider_id: &provider_id };
                let written = if enabled { config::enable_hooks_preference(key) } else { config::disable_hooks_preference(key) };
                if let Err(error) = written {
                    eprintln!("[Pixel Agents] 存 hook 偏好失敗：{error}");
                }
                // 掃描器只有一個 hooks_enabled，跟著 Claude 提供者走。
                if follows_claude_scanners {
                    world.transcript.settings.hooks_enabled = enabled;
                }
            })
            .await?;
    }
    target.send_status(installed).await;
    Ok(())
}

impl ConsentEffects for HookTarget<'_> {
    async fn enable_hooks(&self) {
        if let Err(stopped) = apply_hooks_preference(self, true).await {
            eprintln!("[Pixel Agents] {stopped}");
        }
    }

    async fn disable_hooks(&self) {
        if let Err(stopped) = apply_hooks_preference(self, false).await {
            eprintln!("[Pixel Agents] {stopped}");
        }
    }

    /// 跟開關一樣的移除，但不動偏好。
    async fn uninstall_hooks(&self) {
        self.uninstall_side_effect().await;
    }

    async fn are_hooks_installed(&self) -> std::io::Result<bool> {
        Ok(install::are_hooks_installed(&self.ctx.paths).await)
    }

    /// 存檔由 hooks 區塊的 record_hooks_decline 一次寫好；這裡只同步 World 裡掃描器讀的開關，
    /// 而且只跟著 Claude 提供者（別的提供者的回答不能改 Claude 的猜測式掃描）。
    fn sync_hooks_preference_off(&self) {
        if self.provider.id() != self.ctx.provider.id() {
            return;
        }
        if let Err(stopped) = self.ctx.runtime.exec(|world| world.transcript.settings.hooks_enabled = false) {
            eprintln!("[Pixel Agents] {stopped}");
        }
    }

    async fn report_hooks_status(&self) {
        let installed = install::are_hooks_installed(&self.ctx.paths).await;
        self.send_status(installed).await;
    }
}
