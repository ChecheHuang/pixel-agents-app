//! 測試用的提供者：對話紀錄真的放在暫存資料夾裡（`FakeProvider` 的 session 資料夾永遠是空的）。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Map, Value};

use crate::core::provider::test_support::FakeProvider;
use crate::core::provider::{
    ConsentDisclosure, HookProvider, LaunchCommand, LaunchRequest, LiveSession, NormalizedHookEvent, TeamProvider,
    UsageReportParser,
};

type TitleOf = Box<dyn Fn(&Path) -> Option<String> + Send + Sync>;

/// `all_session_roots` 是 `roots`；`session_dirs(workspace)` 是每個 root 底下以 `normalize_project_path` 命名的資料夾
/// （跟 Claude 一樣）；標題由 `title_of` 決定，`title_reads` 數讀了幾次。
pub struct DiskProvider {
    pub roots: Vec<PathBuf>,
    pub title_of: TitleOf,
    pub title_reads: AtomicUsize,
    inner: FakeProvider,
}

impl DiskProvider {
    pub fn with_roots(roots: Vec<PathBuf>) -> Self {
        Self { roots, title_of: Box::new(|_| None), title_reads: AtomicUsize::new(0), inner: FakeProvider::default() }
    }

    /// 標題是對話紀錄第一行的 `title` 欄位。
    pub fn titled_by_first_line(roots: Vec<PathBuf>) -> Self {
        Self {
            title_of: Box::new(|path| {
                let text = std::fs::read_to_string(path).ok()?;
                let first: Value = serde_json::from_str(text.lines().next()?).ok()?;
                first.get("title")?.as_str().map(str::to_owned)
            }),
            ..Self::with_roots(roots)
        }
    }

    pub fn reads(&self) -> usize {
        self.title_reads.load(Ordering::SeqCst)
    }
}

impl HookProvider for DiskProvider {
    fn id(&self) -> &str {
        self.inner.id()
    }
    fn display_name(&self) -> &str {
        self.inner.display_name()
    }
    fn protocol_version(&self) -> u32 {
        self.inner.protocol_version()
    }
    fn normalize_hook_event(&self, raw: &Map<String, Value>) -> Option<NormalizedHookEvent> {
        self.inner.normalize_hook_event(raw)
    }
    fn consent_disclosure(&self) -> ConsentDisclosure {
        self.inner.consent_disclosure()
    }
    fn format_tool_status(&self, tool_name: &str, input: Option<&Value>) -> String {
        self.inner.format_tool_status(tool_name, input)
    }
    fn permission_exempt_tools(&self) -> &BTreeSet<String> {
        self.inner.permission_exempt_tools()
    }
    fn subagent_tool_names(&self) -> &BTreeSet<String> {
        self.inner.subagent_tool_names()
    }
    fn reading_tools(&self) -> &BTreeSet<String> {
        self.inner.reading_tools()
    }
    fn context_window_for_model(&self, model: Option<&str>) -> Option<u64> {
        self.inner.context_window_for_model(model)
    }
    fn session_dirs(&self, workspace: &Path) -> Vec<PathBuf> {
        let name = crate::core::provider::normalize_project_path(&workspace.to_string_lossy());
        self.roots.iter().map(|root| root.join(&name)).collect()
    }
    fn all_session_roots(&self) -> Vec<PathBuf> {
        self.roots.clone()
    }
    fn live_sessions(&self) -> Option<Vec<LiveSession>> {
        None
    }
    fn build_launch_command(&self, request: &LaunchRequest<'_>) -> LaunchCommand {
        self.inner.build_launch_command(request)
    }
    fn is_inherited_session_env(&self, name: &str) -> bool {
        self.inner.is_inherited_session_env(name)
    }
    fn conversation_title(&self, transcript: &Path) -> Option<String> {
        self.title_reads.fetch_add(1, Ordering::SeqCst);
        (self.title_of)(transcript)
    }
    fn usage_report_parser(&self) -> Option<&dyn UsageReportParser> {
        None
    }
    fn team(&self) -> Option<&dyn TeamProvider> {
        None
    }
}
