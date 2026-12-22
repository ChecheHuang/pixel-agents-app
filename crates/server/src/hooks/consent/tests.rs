//! `consentGate.test.ts` 全部，加上 `consentFlow.test.ts` 裡「執行順序」的部分（用假的設定檔與副作用；
//! 經過 clientMessageHandler 的那半由 client 區塊測）。

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::hooks::claude::consent_copy::{consent_disclosure, CONSENT_INSTALL_HEADLINE};
use crate::hooks::claude::ClaudeProvider;

fn claude() -> ClaudeProvider {
    ClaudeProvider::new(Arc::new(AppPaths::new(std::env::temp_dir().join("pixel-agents-consent-test"))))
}

const ASKABLE: ConsentGateState = ConsentGateState { installed: false, hooks_enabled: true, consent_answered: false, privileged: true };

#[test]
fn asks_only_when_nothing_is_installed_and_nothing_answered() {
    let request = hooks_consent_request(ASKABLE, &claude());
    assert_eq!(
        request,
        Some(ServerMessage::HooksConsentRequest {
            provider_id: "claude".into(),
            headline: CONSENT_INSTALL_HEADLINE.into(),
            disclosure: consent_disclosure(),
        })
    );
    assert!(consent_disclosure().contains("~/.claude/settings.json"));
    let refusals = [
        ConsentGateState { installed: true, ..ASKABLE },
        ConsentGateState { consent_answered: true, ..ASKABLE },
        ConsentGateState { hooks_enabled: false, ..ASKABLE },
        ConsentGateState { privileged: false, ..ASKABLE },
    ];
    for state in refusals {
        assert_eq!(hooks_consent_request(state, &claude()), None, "{state:?}");
    }
}

const UNTOUCHED: ConsentRevisionState = ConsentRevisionState { installed: false, consent: ConsentRecord::Unanswered };
const LANDED: ConsentRevisionState = ConsentRevisionState { installed: true, consent: ConsentRecord::Granted };
const GRANT_ONLY: ConsentRevisionState = ConsentRevisionState { installed: false, consent: ConsentRecord::Granted };
const DECLINED: ConsentRevisionState = ConsentRevisionState { installed: false, consent: ConsentRecord::Declined };

#[test]
fn maps_answers_to_actions() {
    let install = json!("install");
    let never = json!("never");
    let not_now = json!("notNow");
    for state in [UNTOUCHED, LANDED, GRANT_ONLY, DECLINED] {
        assert_eq!(consent_action_for(&install, state), ConsentAction::Install);
    }
    assert_eq!(consent_action_for(&never, UNTOUCHED), ConsentAction::PersistOff);
    assert_eq!(consent_action_for(&never, GRANT_ONLY), ConsentAction::PersistOff);
    assert_eq!(consent_action_for(&never, LANDED), ConsentAction::Disable);
    assert_eq!(consent_action_for(&not_now, UNTOUCHED), ConsentAction::None);
    assert_eq!(consent_action_for(&not_now, LANDED), ConsentAction::Revert);
    assert_eq!(consent_action_for(&not_now, ConsentRevisionState { installed: true, consent: ConsentRecord::Unanswered }), ConsentAction::Revert);
    assert_eq!(consent_action_for(&not_now, GRANT_ONLY), ConsentAction::Revert);
    assert_eq!(consent_action_for(&not_now, DECLINED), ConsentAction::RevertDecline);
    assert_eq!(consent_action_for(&not_now, ConsentRevisionState { installed: true, consent: ConsentRecord::Declined }), ConsentAction::RevertDecline);
}

#[test]
fn junk_never_reads_as_an_answer() {
    let junk = [json!("Install"), json!("INSTALL"), json!(" install"), json!(true), json!(1), json!(null), json!({ "choice": "install" }), json!(["install"]), json!("")];
    for choice in junk {
        for state in [UNTOUCHED, LANDED, DECLINED] {
            assert_eq!(consent_action_for(&choice, state), ConsentAction::None, "{choice}");
        }
    }
}

// ── 執行順序 ──

#[derive(Default)]
struct FakeLedger {
    consent: Cell<Option<ConsentRecord>>,
    /// None = 沒寫（預設開）。
    preference: Cell<Option<bool>>,
}

impl FakeLedger {
    fn with(consent: ConsentRecord, preference: Option<bool>) -> Self {
        Self { consent: Cell::new(Some(consent)), preference: Cell::new(preference) }
    }
}

impl ConsentLedger for FakeLedger {
    fn consent(&self) -> ConsentRecord {
        self.consent.get().unwrap_or(ConsentRecord::Unanswered)
    }
    fn record_decline(&self) -> std::io::Result<()> {
        self.consent.set(Some(ConsentRecord::Declined));
        self.preference.set(Some(false));
        Ok(())
    }
    fn clear_consent(&self) -> std::io::Result<()> {
        self.consent.set(None);
        Ok(())
    }
    fn clear_answer(&self) -> std::io::Result<()> {
        self.consent.set(None);
        self.preference.set(None);
        Ok(())
    }
}

#[derive(Default)]
struct FakeEffects {
    installed: Cell<bool>,
    /// 移除會失敗（設定檔唯讀之類）。
    uninstall_fails: bool,
    /// 讀設定檔會失敗。
    unreadable: bool,
    calls: RefCell<Vec<&'static str>>,
}

impl FakeEffects {
    fn installed() -> Self {
        Self { installed: Cell::new(true), ..Self::default() }
    }
    fn log(&self, call: &'static str) {
        self.calls.borrow_mut().push(call);
    }
    fn calls(&self) -> Vec<&'static str> {
        self.calls.borrow().clone()
    }
}

impl ConsentEffects for FakeEffects {
    async fn enable_hooks(&self) {
        self.log("enable");
        self.installed.set(true);
    }
    async fn disable_hooks(&self) {
        self.log("disable");
        if !self.uninstall_fails {
            self.installed.set(false);
        }
    }
    async fn uninstall_hooks(&self) {
        self.log("uninstall");
        if !self.uninstall_fails {
            self.installed.set(false);
        }
    }
    async fn are_hooks_installed(&self) -> std::io::Result<bool> {
        if self.unreadable {
            return Err(std::io::Error::other("unreadable"));
        }
        Ok(self.installed.get())
    }
    fn sync_hooks_preference_off(&self) {
        self.log("syncOff");
    }
    async fn report_hooks_status(&self) {
        self.log("report");
    }
}

async fn answer(choice: &str, ledger: &FakeLedger, effects: &FakeEffects) {
    let choice = json!(choice);
    run_consent_choice(RunChoice { ledger, choice: &choice, effects }).await;
}

#[tokio::test]
async fn install_takes_the_settings_toggle_path() {
    let (ledger, effects) = (FakeLedger::default(), FakeEffects::default());
    answer("install", &ledger, &effects).await;
    assert_eq!(effects.calls(), vec!["enable"]);
}

#[tokio::test]
async fn never_with_nothing_installed_records_the_decline_without_touching_settings() {
    let (ledger, effects) = (FakeLedger::default(), FakeEffects::default());
    answer("never", &ledger, &effects).await;
    assert_eq!(effects.calls(), vec!["syncOff", "report"]);
    assert_eq!((ledger.consent(), ledger.preference.get()), (ConsentRecord::Declined, Some(false)));
}

#[tokio::test]
async fn a_first_not_now_writes_nothing() {
    let (ledger, effects) = (FakeLedger::default(), FakeEffects::default());
    answer("notNow", &ledger, &effects).await;
    assert!(effects.calls().is_empty());
    assert_eq!((ledger.consent.get(), ledger.preference.get()), (None, None));
}

#[tokio::test]
async fn a_revised_never_uninstalls_then_records_the_decline() {
    let (ledger, effects) = (FakeLedger::with(ConsentRecord::Granted, Some(true)), FakeEffects::installed());
    answer("never", &ledger, &effects).await;
    assert_eq!(effects.calls(), vec!["disable"]);
    assert_eq!(ledger.consent(), ConsentRecord::Declined);
}

#[tokio::test]
async fn a_revised_never_keeps_the_grant_when_removal_fails() {
    let ledger = FakeLedger::with(ConsentRecord::Granted, Some(true));
    let effects = FakeEffects { uninstall_fails: true, ..FakeEffects::installed() };
    answer("never", &ledger, &effects).await;
    assert_eq!(ledger.consent(), ConsentRecord::Granted);
}

#[tokio::test]
async fn a_revised_not_now_reverts_the_install_and_leaves_the_preference() {
    let (ledger, effects) = (FakeLedger::with(ConsentRecord::Granted, Some(true)), FakeEffects::installed());
    answer("notNow", &ledger, &effects).await;
    assert_eq!(effects.calls(), vec!["uninstall", "report"]);
    assert_eq!((ledger.consent.get(), ledger.preference.get()), (None, Some(true)));
}

#[tokio::test]
async fn a_failed_revert_keeps_the_grant() {
    let ledger = FakeLedger::with(ConsentRecord::Granted, Some(true));
    let effects = FakeEffects { uninstall_fails: true, ..FakeEffects::installed() };
    answer("notNow", &ledger, &effects).await;
    assert_eq!(effects.calls(), vec!["uninstall", "report"]);
    assert_eq!(ledger.consent(), ConsentRecord::Granted);
}

#[tokio::test]
async fn a_revised_not_now_clears_a_grant_left_by_a_failed_install() {
    let (ledger, effects) = (FakeLedger::with(ConsentRecord::Granted, None), FakeEffects::default());
    answer("notNow", &ledger, &effects).await;
    assert_eq!(effects.calls(), vec!["report"]);
    assert_eq!(ledger.consent.get(), None);
}

#[tokio::test]
async fn a_revised_not_now_takes_back_a_decline_entirely() {
    let (ledger, effects) = (FakeLedger::with(ConsentRecord::Declined, Some(false)), FakeEffects::default());
    answer("notNow", &ledger, &effects).await;
    assert_eq!(effects.calls(), vec!["report"]);
    assert_eq!((ledger.consent.get(), ledger.preference.get()), (None, None));
}

#[tokio::test]
async fn a_decline_over_entries_that_cannot_be_removed_is_kept() {
    let ledger = FakeLedger::with(ConsentRecord::Declined, Some(false));
    let effects = FakeEffects { uninstall_fails: true, ..FakeEffects::installed() };
    answer("notNow", &ledger, &effects).await;
    assert_eq!(effects.calls(), vec!["uninstall", "report"]);
    assert_eq!((ledger.consent(), ledger.preference.get()), (ConsentRecord::Declined, Some(false)));
}

#[tokio::test]
async fn an_unreadable_settings_file_never_leads_to_an_uninstall() {
    let ledger = FakeLedger::with(ConsentRecord::Granted, Some(true));
    let effects = FakeEffects { unreadable: true, ..FakeEffects::installed() };
    answer("never", &ledger, &effects).await;
    assert_eq!(effects.calls(), vec!["syncOff", "report"], "讀不到 = 沒裝 → 只記拒絕");
}

#[tokio::test]
async fn never_then_failed_install_then_not_now_brings_the_ask_back() {
    let ledger = FakeLedger::default();
    let effects = FakeEffects::default();
    answer("never", &ledger, &effects).await;
    // 安裝失敗：允許已經記下（取代拒絕時 grant 會刪掉偏好），磁碟上沒有東西
    ledger.consent.set(Some(ConsentRecord::Granted));
    ledger.preference.set(None);
    answer("notNow", &ledger, &effects).await;
    assert_eq!((ledger.consent.get(), ledger.preference.get()), (None, None));
}
