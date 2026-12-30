// release 版不跳黑色主控台視窗
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_log;
mod app_port;
// pixel-agents 的後端：程序內的 Rust server（crates/server）
mod backend;
mod bmad;
mod bundled_archive;
mod character_maker;
mod chats;
mod claude_sessions;
mod desktop_capture;
#[cfg(windows)]
mod dev_cdp;
mod desktop_guard;
mod desktop_input;
mod desktop_ocr;
mod desktop_read;
mod desktop_uia;
mod desktop_watch;
mod desktop_ops;
mod downloads;
mod browser;
mod browser_devtools;
mod browser_history;
mod conversations;
#[cfg(windows)]
mod embedded_helpers;
mod file_drop;
mod find_claude;
mod files;
#[cfg(windows)]
mod first_show;
mod git;
// 信封（Sender、envelope）只有 pixel-agents-mcp 用
#[allow(dead_code)]
mod handoff;
mod ide;
#[cfg(target_os = "macos")]
mod mac_notice;
#[cfg(target_os = "macos")]
mod mac_snapshot;
mod mcp_bridge;
mod notify;
mod page_notice;
mod office_window;
mod pages;
mod recording;
mod recording_audio;
mod chrome;
mod shells;
mod speech;
mod attention;
mod tunnels;
mod verified_download;
// Claude Desktop 的 MCP 讀 agent 狀態與終端機的程式；小程式的「交接給…」也用同一份
#[path = "bin/pixel-agents-mcp/office.rs"]
#[allow(dead_code)]
mod office;
#[path = "bin/pixel-agents-mcp/terminal.rs"]
#[allow(dead_code)]
mod terminal;
mod terminal_key;
// 收件匣「最近做了什麼」「用量」：最近 7 天各對話的最後回覆與估算用量
mod activity;
// 讀 agent 對話紀錄的最後一則回覆（跨 agent 傳成果用）
mod transcript;
mod devtunnels;
// 用手機 LINE 傳訊息給 Claude（設定 → LINE 遙控）
mod line;
// 手機連線：同一個 Wi‑Fi 的手機掃 QR Code 看 agent 狀態、回答問題（設定 → 手機連線）
mod lan;
mod lan_camera;
mod security_reports;
mod self_update;
mod update_check;
mod phone_push;
mod lan_tls;
mod port_proxy;
mod instances;
#[cfg(any(unix, test))]
mod login_path;
mod node_runtime;
mod plugin_hook;
mod weather;
mod webview_busy;
mod webview_memory;
mod skills;

use std::{path::PathBuf, thread, time::Duration};

use tauri::{
    menu::{Menu, MenuBuilder},
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

/// 對外的埠：3100，開發版可用 PIXEL_AGENTS_APP_PORT 改（app_port.rs，pixel-agents-mcp 讀同一份）
fn port() -> u16 {
    app_port::port()
}
const MAIN_WINDOW: &str = "main";
/// 主視窗「還原」時的大小（預設是最大化）
const MAIN_WINDOW_SIZE: (f64, f64) = (1100.0, 760.0);
// 開發版（cargo build 的 target\debug）常和正式版同時開著驗收，標題要一眼分得出來
const MAIN_WINDOW_TITLE: &str = if cfg!(debug_assertions) { "工坊（開發版）" } else { "工坊" };

// ---- 配色主題（前端見 theme.js）----

/// (id, 選單名稱)；id 要跟 theme.js 的 THEMES 一致
const THEMES: [(&str, &str); 14] = [
    ("purple", "夜幕紫（預設）"),
    ("ocean", "深海藍"),
    ("forest", "森林綠"),
    ("sakura", "櫻花粉"),
    ("amber", "琥珀橘"),
    ("mono", "黑白"),
    ("dracula", "Dracula"),
    ("latte", "奶茶米白（淡色）"),
    ("mint", "薄荷綠（淡色）"),
    ("nord", "Nord 冷灰藍"),
    ("gruvbox", "Gruvbox 暖棕"),
    ("tokyo", "Tokyo Night"),
    ("contrast", "高對比（黑底白字）"),
    ("snow", "雪白（淡色）"),
];
/// 跟 theme.js 的 LIGHT_THEMES 一致
const LIGHT_THEMES: [&str; 3] = ["latte", "mint", "snow"];

fn is_light_theme(theme: &str) -> bool {
    LIGHT_THEMES.contains(&theme)
}
const THEME_FILE: &str = "theme";

fn saved_theme() -> &'static str {
    let saved =
        platform::app_dir().and_then(|dir| std::fs::read_to_string(dir.join(THEME_FILE)).ok());
    THEMES
        .iter()
        .map(|(id, _)| *id)
        .find(|id| saved.as_deref().map(str::trim) == Some(*id))
        .unwrap_or(THEMES[0].0)
}

fn switch_theme(app: &AppHandle, theme: &str) {
    if let Some(dir) = platform::app_dir() {
        let saved = std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(dir.join(THEME_FILE), theme))
            .and_then(|_| {
                std::fs::write(dir.join(CLAUDE_SETTINGS_FILE), claude_settings_json(theme))
            });
        if let Err(e) = saved {
            eprintln!("主題存檔失敗：{e}");
        }
    }
    // 主畫面（視窗裡還有瀏覽器的子 webview 時，get_webview_window 找不到，要用 get_webview）
    if let Some(webview) = app.get_webview(MAIN_WINDOW) {
        let id = serde_json::to_string(theme).unwrap_or_default();
        let _ = webview.eval(format!(
            "window.__PA_THEME={id};window.__pixelAgentsApp?.setTheme?.({id})"
        ));
    }
}

/// 頁面上「外觀」面板選主題：存檔、通知頁面
#[tauri::command]
async fn set_theme(app: AppHandle, theme: String) -> Result<(), String> {
    if !THEMES.iter().any(|(id, _)| *id == theme) {
        return Err(format!("不認得的主題：{theme}"));
    }
    switch_theme(&app, &theme);
    Ok(())
}

/// 小程式「+」開的 Claude 都會由 shim 帶上 `--settings claude-settings.json --plugin-dir plugin`。
/// 只影響這些 agent，不動使用者自己的 ~/.claude。
/// language 是 Claude Code 內建設定（系統提示要求用這個語言回覆）；思考語言由 plugin 的 SessionStart hook 要求
const CLAUDE_SETTINGS_FILE: &str = "claude-settings.json";
const CLAUDE_LANGUAGE: &str = "Traditional Chinese (Taiwan)";
/// 設定面板「省額度模式」存檔：開著時新開的 agent 用 Sonnet、思考強度 medium。
/// 檔名與指令名的 advisor 是舊稱（以前還會請教 Opus，Claude Code 已棄用 advisor）；改名會讓使用者存的開關與設定備份失效
const ADVISOR_MODE_FILE: &str = "advisor-mode";
const ADVISOR_MAIN_MODEL: &str = "sonnet";
const ADVISOR_EFFORT_LEVEL: &str = "medium";

fn is_advisor_mode() -> bool {
    platform::app_dir()
        .and_then(|dir| std::fs::read_to_string(dir.join(ADVISOR_MODE_FILE)).ok())
        .is_some_and(|saved| saved.trim() == "1")
}

/// 淡色主題時 Claude 也用 light 主題（它的顏色是固定色碼，深色主題的淺灰字放在淺底上看不見）；
/// Dracula 用 dark-ansi：Claude 改用終端機的 16 色，字才會變成 theme.js 設的 Dracula 配色。
/// 其他深色主題不指定，沿用使用者自己的設定。只影響之後新開的 agent
fn claude_theme_of(theme: &str) -> Option<&'static str> {
    if is_light_theme(theme) {
        return Some("light");
    }
    (theme == ANSI_COLOR_THEME).then_some("dark-ansi")
}
/// 終端機配色交給 16 色的主題（跟 theme.js 的 DRACULA_TERMINAL_COLORS 對應）
const ANSI_COLOR_THEME: &str = "dracula";

/// Claude 權限規則裡的絕對路徑：開頭兩條斜線，Windows 的 C:\a 寫成 //c/a（純計算）
fn permission_path(path: &str) -> String {
    let slashed = path.replace('\\', "/");
    match slashed.split_once(':') {
        Some((drive, rest)) => format!("//{}{rest}", drive.to_lowercase()),
        None => format!("/{slashed}"),
    }
}

fn claude_settings_json(theme: &str) -> String {
    let mut settings = serde_json::json!({ "language": CLAUDE_LANGUAGE });
    if let Some(claude_theme) = claude_theme_of(theme) {
        settings["theme"] = serde_json::json!(claude_theme);
    }
    // 截圖（貼上的圖、頁面框選的圖）存在系統暫存資料夾，在 agent 的工作資料夾外面；不列進來 Claude 每次讀圖都會跳出「要不要允許讀工作資料夾以外的檔案」。
    // answer-me-with-html 的頁面資料夾同理：頁面分頁可以拖進終端機給 Claude 讀
    let temp_images = std::env::temp_dir().join(file_drop::TEMP_DIR_NAME).to_string_lossy().into_owned();
    let am_home = platform::app_dir().map(|dir| pages::am_home(&dir).to_string_lossy().into_owned());
    settings["permissions"] = serde_json::json!({
        "additionalDirectories": std::iter::once(temp_images).chain(am_home).collect::<Vec<_>>(),
    });
    // security-audit 的說明分成很多檔，也在工作資料夾外面：不放行的話按「🛡 資安檢查」會先跳出詢問。只給讀，而且只有這一個 skill
    if let Some(dir) = platform::app_dir() {
        let skill = dir.join(PLUGIN_DIR).join("skills").join("security-audit");
        settings["permissions"]["allow"] = serde_json::json!([format!("Read({}/**)", permission_path(&skill.to_string_lossy()))]);
    }
    // answer-me-with-html：頁面與設定放在小程式資料夾（「頁面」檢視從這裡讀）、不自己開瀏覽器、不連網檢查更新（版本釘在小程式裡）
    if let Some(dir) = platform::app_dir() {
        settings["env"] = serde_json::json!({
            "AM_HOME": pages::am_home(&dir).to_string_lossy(),
            // 頁面寫到 agent 的工作資料夾底下的 .answers（相對路徑，am 以執行當下的資料夾為準）；寫不進去 am 退回 AM_HOME 的 pages
            "AM_PAGES_DIR": pages::PROJECT_PAGES_DIR,
            "AM_NO_OPEN": "1",
            "AM_NO_UPDATE_CHECK": "1",
        });
    }
    // --settings 的優先順序高於使用者的 ~/.claude/settings.json，所以只影響小程式開的 agent；關著時不指定，沿用使用者自己的模型
    if is_advisor_mode() {
        settings["model"] = serde_json::json!(ADVISOR_MAIN_MODEL);
        // thinking token 算輸出 token；medium 對一般寫程式夠用。idle compaction 刻意保留（使用者認為重要）
        settings["effortLevel"] = serde_json::json!(ADVISOR_EFFORT_LEVEL);
        // 閒置時 Claude Code 會自己送請求產生「下一句建議」與「回來時的一行回顧」，省額度模式下關掉
        settings["promptSuggestionEnabled"] = serde_json::json!(false);
        settings["awaySummaryEnabled"] = serde_json::json!(false);
    }
    settings.to_string()
}
const PLUGIN_DIR: &str = "plugin";

/// plugin 內容編進執行檔，啟動時寫出，不必另外打包檔案
/// （hooks/hooks.json 不在這裡：要看 hook 程式在不在才決定內容，見 plugin_hook.rs）
const PLUGIN_FILES: [(&str, &str); 66] = [
    (".claude-plugin/plugin.json", include_str!("../plugin/.claude-plugin/plugin.json")),
    ("skills/ask-me/SKILL.md", include_str!("../plugin/skills/ask-me/SKILL.md")),
    ("skills/connect-browser/SKILL.md", include_str!("../plugin/skills/connect-browser/SKILL.md")),
    (
        "skills/connect-browser/references/chrome-devtools-mcp.md",
        include_str!("../plugin/skills/connect-browser/references/chrome-devtools-mcp.md"),
    ),
    ("skills/app-browser/SKILL.md", include_str!("../plugin/skills/app-browser/SKILL.md")),
    // answer-me-with-html（MIT，https://github.com/QingYunA/answer-me-with-html，釘在 v0.6.4）；SKILL.md 另外依設定產生，見 html_skill_md
    ("skills/answer-me-with-html/scripts/am.mjs", include_str!("../plugin/skills/answer-me-with-html/scripts/am.mjs")),
    ("skills/answer-me-with-html/references/codebase.md", include_str!("../plugin/skills/answer-me-with-html/references/codebase.md")),
    ("skills/answer-me-with-html/references/settings.md", include_str!("../plugin/skills/answer-me-with-html/references/settings.md")),
    ("skills/answer-me-with-html/references/video.md", include_str!("../plugin/skills/answer-me-with-html/references/video.md")),
    ("skills/answer-me-with-html/licenses/OFL-Bangers.txt", include_str!("../plugin/skills/answer-me-with-html/licenses/OFL-Bangers.txt")),
    ("skills/answer-me-with-html/LICENSE", include_str!("../plugin/skills/answer-me-with-html/LICENSE")),
    // humanizer（MIT，https://github.com/blader/humanizer，釘在 a32f244）：把有 AI 味的文字改得像人寫的
    ("skills/humanizer/SKILL.md", include_str!("../plugin/skills/humanizer/SKILL.md")),
    ("skills/humanizer/LICENSE", include_str!("../plugin/skills/humanizer/LICENSE")),
    // deslop（Apache-2.0，https://github.com/getsentry/skills，釘在 e5fc9c5，原檔未修改；Sentry 後來從 repo 移除了這個 skill）：清掉分支裡 AI 加的多餘註解與檢查
    ("skills/deslop/SKILL.md", include_str!("../plugin/skills/deslop/SKILL.md")),
    ("skills/deslop/LICENSE", include_str!("../plugin/skills/deslop/LICENSE")),
    // security-audit（MIT，https://github.com/cloudflare/security-audit-skill，釘在 ff8913c）：Git 面板「🛡 資安檢查」用（security-check.js）。
    // 只帶 diff review 與 unit review 會用到的檔案（測試、six-phase、CI 範例不帶，約 1 MB）；SKILL.md 加了 disable-model-invocation 與一段「少了哪些」的說明
    ("skills/security-audit/SKILL.md", include_str!("../plugin/skills/security-audit/SKILL.md")),
    ("skills/security-audit/UNIT-REVIEW.md", include_str!("../plugin/skills/security-audit/UNIT-REVIEW.md")),
    ("skills/security-audit/DIFF-REVIEW.md", include_str!("../plugin/skills/security-audit/DIFF-REVIEW.md")),
    ("skills/security-audit/DELEGATION.md", include_str!("../plugin/skills/security-audit/DELEGATION.md")),
    ("skills/security-audit/THREAT-MODEL.md", include_str!("../plugin/skills/security-audit/THREAT-MODEL.md")),
    ("skills/security-audit/ORG-CONTEXT-TEMPLATE.md", include_str!("../plugin/skills/security-audit/ORG-CONTEXT-TEMPLATE.md")),
    ("skills/security-audit/prompt-parts.md", include_str!("../plugin/skills/security-audit/prompt-parts.md")),
    ("skills/security-audit/ATTACK-CLASSES.md", include_str!("../plugin/skills/security-audit/ATTACK-CLASSES.md")),
    ("skills/security-audit/AI-AND-LLM.md", include_str!("../plugin/skills/security-audit/AI-AND-LLM.md")),
    ("skills/security-audit/CLIENT-SIDE.md", include_str!("../plugin/skills/security-audit/CLIENT-SIDE.md")),
    ("skills/security-audit/CLOUD-AND-DEPLOYMENT.md", include_str!("../plugin/skills/security-audit/CLOUD-AND-DEPLOYMENT.md")),
    ("skills/security-audit/DATA-ISOLATION-AND-LIFECYCLE.md", include_str!("../plugin/skills/security-audit/DATA-ISOLATION-AND-LIFECYCLE.md")),
    ("skills/security-audit/DESKTOP-MOBILE-AND-LOCAL-IPC.md", include_str!("../plugin/skills/security-audit/DESKTOP-MOBILE-AND-LOCAL-IPC.md")),
    ("skills/security-audit/MEMORY-SAFETY-AND-BINARY.md", include_str!("../plugin/skills/security-audit/MEMORY-SAFETY-AND-BINARY.md")),
    ("skills/security-audit/PROTOCOLS-RPC-AND-MESSAGING.md", include_str!("../plugin/skills/security-audit/PROTOCOLS-RPC-AND-MESSAGING.md")),
    ("skills/security-audit/RESOURCE-EXHAUSTION-AND-AVAILABILITY.md", include_str!("../plugin/skills/security-audit/RESOURCE-EXHAUSTION-AND-AVAILABILITY.md")),
    ("skills/security-audit/SUPPLY-CHAIN-AND-RELEASE.md", include_str!("../plugin/skills/security-audit/SUPPLY-CHAIN-AND-RELEASE.md")),
    ("skills/security-audit/WEB-PROTOCOL-AND-AUTH.md", include_str!("../plugin/skills/security-audit/WEB-PROTOCOL-AND-AUTH.md")),
    ("skills/security-audit/FRAMEWORK-DEFAULTS.md", include_str!("../plugin/skills/security-audit/FRAMEWORK-DEFAULTS.md")),
    ("skills/security-audit/advise.cjs", include_str!("../plugin/skills/security-audit/advise.cjs")),
    ("skills/security-audit/attack-classes.cjs", include_str!("../plugin/skills/security-audit/attack-classes.cjs")),
    ("skills/security-audit/framework-defaults.cjs", include_str!("../plugin/skills/security-audit/framework-defaults.cjs")),
    ("skills/security-audit/org-context.cjs", include_str!("../plugin/skills/security-audit/org-context.cjs")),
    ("skills/security-audit/safe-git.cjs", include_str!("../plugin/skills/security-audit/safe-git.cjs")),
    ("skills/security-audit/safe-open.cjs", include_str!("../plugin/skills/security-audit/safe-open.cjs")),
    ("skills/security-audit/target-files.cjs", include_str!("../plugin/skills/security-audit/target-files.cjs")),
    ("skills/security-audit/delegate/run-agents.cjs", include_str!("../plugin/skills/security-audit/delegate/run-agents.cjs")),
    ("skills/security-audit/deps/parsers.cjs", include_str!("../plugin/skills/security-audit/deps/parsers.cjs")),
    ("skills/security-audit/deps/scan-deps.cjs", include_str!("../plugin/skills/security-audit/deps/scan-deps.cjs")),
    ("skills/security-audit/diff-review/build-packet.cjs", include_str!("../plugin/skills/security-audit/diff-review/build-packet.cjs")),
    ("skills/security-audit/diff-review/gate.cjs", include_str!("../plugin/skills/security-audit/diff-review/gate.cjs")),
    ("skills/security-audit/diff-review/instructions.md", include_str!("../plugin/skills/security-audit/diff-review/instructions.md")),
    ("skills/security-audit/diff-review/verify.md", include_str!("../plugin/skills/security-audit/diff-review/verify.md")),
    ("skills/security-audit/unit-review/candidate-rules.md", include_str!("../plugin/skills/security-audit/unit-review/candidate-rules.md")),
    ("skills/security-audit/unit-review/chain.md", include_str!("../plugin/skills/security-audit/unit-review/chain.md")),
    ("skills/security-audit/unit-review/cross-unit.md", include_str!("../plugin/skills/security-audit/unit-review/cross-unit.md")),
    ("skills/security-audit/unit-review/dep-parser.md", include_str!("../plugin/skills/security-audit/unit-review/dep-parser.md")),
    ("skills/security-audit/unit-review/entry-group.md", include_str!("../plugin/skills/security-audit/unit-review/entry-group.md")),
    ("skills/security-audit/unit-review/entry-inventory.md", include_str!("../plugin/skills/security-audit/unit-review/entry-inventory.md")),
    ("skills/security-audit/unit-review/instructions.md", include_str!("../plugin/skills/security-audit/unit-review/instructions.md")),
    ("skills/security-audit/unit-review/lifecycle-flow.md", include_str!("../plugin/skills/security-audit/unit-review/lifecycle-flow.md")),
    ("skills/security-audit/unit-review/lifecycle-inventory.md", include_str!("../plugin/skills/security-audit/unit-review/lifecycle-inventory.md")),
    ("skills/security-audit/unit-review/variant.md", include_str!("../plugin/skills/security-audit/unit-review/variant.md")),
    ("skills/security-audit/unit-review/verify.md", include_str!("../plugin/skills/security-audit/unit-review/verify.md")),
    ("skills/security-audit/unit-review/cross-unit.cjs", include_str!("../plugin/skills/security-audit/unit-review/cross-unit.cjs")),
    ("skills/security-audit/unit-review/final-report.cjs", include_str!("../plugin/skills/security-audit/unit-review/final-report.cjs")),
    ("skills/security-audit/unit-review/merge-units.cjs", include_str!("../plugin/skills/security-audit/unit-review/merge-units.cjs")),
    ("skills/security-audit/unit-review/plan-units.cjs", include_str!("../plugin/skills/security-audit/unit-review/plan-units.cjs")),
    ("skills/security-audit/LICENSE", include_str!("../plugin/skills/security-audit/LICENSE")),
    // xss-audit（MIT，https://github.com/songjianyang/xss-audit，釘在 1cd6fc2）；SKILL.md 只加了 disable-model-invocation
    ("skills/xss-audit/SKILL.md", include_str!("../plugin/skills/xss-audit/SKILL.md")),
    ("skills/xss-audit/LICENSE", include_str!("../plugin/skills/xss-audit/LICENSE")),
];

/// 「用 HTML 回答」skill 的觸發方式：預設只在使用者要求時才用；打開「主動」後恢復原作者設計的「有圖比較好懂就主動產頁面」。
/// 差別只在 SKILL.md 的 description（Claude 靠它決定要不要用），所以由設定決定寫哪一份；只影響之後新開的 agent
const HTML_PROACTIVE_FILE: &str = "html-proactive";
/// 使用者在設定面板上傳的 HTML 模板：複製進新的對話資料夾時用的檔名
const HTML_TEMPLATE_FILE: &str = "template.html";
const HTML_SKILL_PATH: &str = "skills/answer-me-with-html/SKILL.md";
const HTML_SKILL_TEMPLATE: &str = include_str!("../plugin/skills/answer-me-with-html/SKILL.md");
const HTML_DESCRIPTION_MANUAL: &str = include_str!("../plugin/skills/answer-me-with-html/description-manual.txt");
const HTML_DESCRIPTION_PROACTIVE: &str = include_str!("../plugin/skills/answer-me-with-html/description-proactive.txt");

fn is_html_proactive() -> bool {
    platform::app_dir()
        .and_then(|dir| std::fs::read_to_string(dir.join(HTML_PROACTIVE_FILE)).ok())
        .is_some_and(|saved| saved.trim() == "1")
}

fn html_skill_md(is_proactive: bool) -> String {
    let description = if is_proactive { HTML_DESCRIPTION_PROACTIVE } else { HTML_DESCRIPTION_MANUAL };
    // JSON 字串（雙引號、跳脫）同時是合法的 YAML 單行字串，description 裡有冒號、引號也不怕
    let quoted = serde_json::to_string(description.trim()).unwrap_or_default();
    HTML_SKILL_TEMPLATE.replace("__PA_DESCRIPTION__", &quoted)
}

/// 設定面板的開關讀取目前狀態
#[tauri::command]
fn html_proactive() -> bool {
    is_html_proactive()
}

/// 設定面板「上傳 HTML 模板」：選一個 .html，建一個新的對話資料夾（名字同 create_chat_folder）把它複製成 template.html，
/// 回傳對話資料夾路徑，前端在那裡開一個 Claude 把模板轉成主題（檔案在 Claude 的工作資料夾裡，讀它不用另外問權限）；取消就是 None
#[tauri::command]
async fn pick_html_template(chat_name: String) -> Result<Option<String>, String> {
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title("選擇 HTML 模板")
        .add_filter("HTML", &["html", "htm"])
        .pick_file()
        .await
    else {
        return Ok(None);
    };
    let folder = create_chat_folder(chat_name)?;
    std::fs::copy(file.path(), std::path::Path::new(&folder).join(HTML_TEMPLATE_FILE)).map_err(|e| e.to_string())?;
    Ok(Some(folder))
}

/// 設定備份檔的大小上限：正常只有幾十 KB（含終端機背景圖也才幾 MB），太大多半選錯檔
const MAX_SETTINGS_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// 設定「進階 → 整份設定 → 匯入」：選一個匯出的 .json，回傳內容（格式由 settings-backup.js 檢查）；取消就是 None
#[tauri::command]
async fn pick_settings_file() -> Result<Option<String>, String> {
    let Some(file) = rfd::AsyncFileDialog::new().set_title("選擇設定備份檔").add_filter("JSON", &["json"]).pick_file().await else {
        return Ok(None);
    };
    let size = std::fs::metadata(file.path()).map_err(|e| e.to_string())?.len();
    if size > MAX_SETTINGS_FILE_BYTES {
        return Err(format!("檔案太大（{} MB），不像是工坊的設定備份", size / 1024 / 1024));
    }
    std::fs::read_to_string(file.path()).map(Some).map_err(|e| format!("讀不到檔案：{e}"))
}

/// 模板轉成的自訂主題名稱（跟 settings-integration.js 的 TEMPLATE_THEME 一致）
const TEMPLATE_THEME: &str = "my-template";

fn template_theme_file(app_dir: &std::path::Path) -> std::path::PathBuf {
    pages::am_home(app_dir).join("themes").join(format!("{TEMPLATE_THEME}.json"))
}

/// 設定面板：模板做成的主題在不在（決定要不要顯示「清除」）
#[tauri::command]
fn html_template_applied() -> bool {
    platform::app_dir().is_some_and(|dir| template_theme_file(&dir).exists())
}

/// 設定面板「清除 HTML 模板」：刪掉模板做成的主題；預設主題是它的話改回自動（設定檔拿掉 theme）
#[tauri::command]
fn clear_html_template() -> Result<(), String> {
    let dir = platform::app_dir().ok_or("找不到小程式資料夾")?;
    let theme_file = template_theme_file(&dir);
    if theme_file.exists() {
        std::fs::remove_file(&theme_file).map_err(|e| format!("刪除主題失敗：{e}"))?;
    }
    let config_path = pages::am_home(&dir).join("config.json");
    let Ok(text) = std::fs::read_to_string(&config_path) else {
        return Ok(());
    };
    let mut config: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("設定檔格式不對：{e}"))?;
    let uses_template = config.get("theme").and_then(|theme| theme.as_str()) == Some(TEMPLATE_THEME);
    if !uses_template {
        return Ok(());
    }
    if let Some(map) = config.as_object_mut() {
        map.remove("theme");
    }
    let pretty = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    std::fs::write(&config_path, format!("{pretty}\n")).map_err(|e| format!("寫入設定檔失敗：{e}"))
}

/// 設定面板的開關：存檔並重寫 SKILL.md（新開的 agent 才會讀到）
#[tauri::command]
fn set_html_proactive(enabled: bool) -> Result<(), String> {
    let dir = platform::app_dir().ok_or("找不到小程式資料夾")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(HTML_PROACTIVE_FILE), if enabled { "1" } else { "0" }).map_err(|e| e.to_string())?;
    write_file(&dir.join(PLUGIN_DIR).join(HTML_SKILL_PATH), &html_skill_md(enabled)).ok_or("寫入 SKILL.md 失敗")?;
    Ok(())
}

/// 設定面板「省額度模式」開關讀取目前狀態
#[tauri::command]
fn advisor_mode() -> bool {
    is_advisor_mode()
}

/// 設定面板「省額度模式」開關：存檔並重寫 claude-settings.json（新開的 agent 才會讀到）
#[tauri::command]
fn set_advisor_mode(enabled: bool) -> Result<(), String> {
    let dir = platform::app_dir().ok_or("找不到小程式資料夾")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(ADVISOR_MODE_FILE), if enabled { "1" } else { "0" }).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(CLAUDE_SETTINGS_FILE), claude_settings_json(saved_theme())).map_err(|e| e.to_string())
}

/// 「寫程式風格」skill：預設開；關掉就不寫出 SKILL.md（Claude 就看不到它）。只影響之後新開的 agent
const CODING_STYLE_FILE: &str = "coding-style";
const CODING_STYLE_SKILL_PATH: &str = "skills/coding-style/SKILL.md";
const CODING_STYLE_SKILL: &str = include_str!("../plugin/skills/coding-style/SKILL.md");

fn is_coding_style_on() -> bool {
    platform::app_dir()
        .and_then(|dir| std::fs::read_to_string(dir.join(CODING_STYLE_FILE)).ok())
        .is_none_or(|saved| saved.trim() != "0")
}

/// 依開關寫出或拿掉 SKILL.md
fn sync_coding_style_skill(plugin_dir: &std::path::Path, is_on: bool) -> Option<()> {
    let skill = plugin_dir.join(CODING_STYLE_SKILL_PATH);
    if is_on {
        return write_file(&skill, CODING_STYLE_SKILL);
    }
    match std::fs::remove_file(&skill) {
        Ok(()) => Some(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(()),
        Err(_) => None,
    }
}

/// 設定面板「寫程式風格」勾選框讀取目前狀態
#[tauri::command]
fn coding_style() -> bool {
    is_coding_style_on()
}

/// 設定面板「寫程式風格」勾選框：存檔並寫出／拿掉 SKILL.md（新開的 agent 才會讀到）
#[tauri::command]
fn set_coding_style(enabled: bool) -> Result<(), String> {
    let dir = platform::app_dir().ok_or("找不到小程式資料夾")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(CODING_STYLE_FILE), if enabled { "1" } else { "0" }).map_err(|e| e.to_string())?;
    sync_coding_style_skill(&dir.join(PLUGIN_DIR), enabled).ok_or("更新 SKILL.md 失敗".to_string())
}

/// connect-browser 用的 chrome-devtools MCP；Windows 要經 cmd 才找得到 npx
#[cfg(windows)]
const PLUGIN_MCP_JSON: &str = r#"{ "mcpServers": { "chrome-devtools": { "command": "cmd", "args": ["/c", "npx", "-y", "chrome-devtools-mcp@1.16.0", "--autoConnect"] } } }"#;
#[cfg(unix)]
const PLUGIN_MCP_JSON: &str = r#"{ "mcpServers": { "chrome-devtools": { "command": "npx", "args": ["-y", "chrome-devtools-mcp@1.16.0", "--autoConnect"] } } }"#;

/// 終端機內建背景照片（Unsplash，免費授權），編進執行檔。
/// 頁面是遠端的 http://127.0.0.1:3100，用自訂協定提供：Windows 是 http://pa-bg.localhost/…，Mac 是 pa-bg://localhost/…
const BACKGROUND_SCHEME: &str = "pa-bg";
const BACKGROUND_FILES: [(&str, &[u8]); 20] = [
    ("/fuji.jpg", include_bytes!("../backgrounds/fuji.jpg")),
    ("/fuji-thumb.jpg", include_bytes!("../backgrounds/fuji-thumb.jpg")),
    ("/moraine.jpg", include_bytes!("../backgrounds/moraine.jpg")),
    ("/moraine-thumb.jpg", include_bytes!("../backgrounds/moraine-thumb.jpg")),
    ("/kyoto.jpg", include_bytes!("../backgrounds/kyoto.jpg")),
    ("/kyoto-thumb.jpg", include_bytes!("../backgrounds/kyoto-thumb.jpg")),
    ("/braies.jpg", include_bytes!("../backgrounds/braies.jpg")),
    ("/braies-thumb.jpg", include_bytes!("../backgrounds/braies-thumb.jpg")),
    ("/paris.jpg", include_bytes!("../backgrounds/paris.jpg")),
    ("/paris-thumb.jpg", include_bytes!("../backgrounds/paris-thumb.jpg")),
    ("/iceland.jpg", include_bytes!("../backgrounds/iceland.jpg")),
    ("/iceland-thumb.jpg", include_bytes!("../backgrounds/iceland-thumb.jpg")),
    ("/bali.jpg", include_bytes!("../backgrounds/bali.jpg")),
    ("/bali-thumb.jpg", include_bytes!("../backgrounds/bali-thumb.jpg")),
    ("/santorini.jpg", include_bytes!("../backgrounds/santorini.jpg")),
    ("/santorini-thumb.jpg", include_bytes!("../backgrounds/santorini-thumb.jpg")),
    ("/wanaka.jpg", include_bytes!("../backgrounds/wanaka.jpg")),
    ("/wanaka-thumb.jpg", include_bytes!("../backgrounds/wanaka-thumb.jpg")),
    ("/aurora.jpg", include_bytes!("../backgrounds/aurora.jpg")),
    ("/aurora-thumb.jpg", include_bytes!("../backgrounds/aurora-thumb.jpg")),
];

fn serve_background(path: &str) -> tauri::http::Response<Vec<u8>> {
    let Some((_, bytes)) = BACKGROUND_FILES.iter().find(|(name, _)| *name == path) else {
        return tauri::http::Response::builder().status(404).body(Vec::new()).unwrap();
    };
    tauri::http::Response::builder()
        .header("Content-Type", "image/jpeg")
        .header("Cache-Control", "max-age=31536000, immutable")
        .body(bytes.to_vec())
        .unwrap()
}

/// 「開終端機」：pixel-agents 只會在 PTY 裡跑 `claude`，所以由頁面先呼叫 arm_shell_launch 留下記號（寫入當下的 Unix 秒數），
/// 緊接著開的那一個由 shim 讀到記號、刪掉，改開 shell。記號只在 15 秒內有效（claude-shim.rs 與 Mac 腳本各寫一份同樣的值），
/// 中途取消也不會讓之後的「+」誤開成 shell
const SHELL_LAUNCH_FILE: &str = "shell-launch";

/// 叫出系統的選資料夾視窗；取消回 None
#[tauri::command]
async fn pick_folder() -> Option<String> {
    let folder = rfd::AsyncFileDialog::new()
        .set_title("選擇資料夾")
        .pick_folder()
        .await?;
    Some(folder.path().to_string_lossy().into_owned())
}

/// 拖進視窗的路徑裡挑出資料夾（拖資料夾進來＝加進清單並啟動 agent，見 file-drop.js）
#[tauri::command]
async fn existing_directories(paths: Vec<String>) -> Vec<String> {
    paths.into_iter().filter(|path| std::path::Path::new(path).is_dir()).collect()
}

/// 「💬 新對話」用的資料夾：放在小程式資料夾的 chats 底下，每段對話一個（名字由頁面用本地時間給，例如 2026-12-10-153012）。
/// Claude Code 一定要有工作資料夾才能啟動；這樣使用者不必選資料夾，對話之間的檔案也不會混在一起、不會碰到使用者的專案
pub(crate) const CHATS_DIR: &str = "chats";

#[tauri::command]
fn create_chat_folder(name: String) -> Result<String, String> {
    let is_safe = !name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_digit() || c == '-');
    if !is_safe {
        return Err("對話資料夾的名字只能是數字與 -".to_string());
    }
    let parent = platform::app_dir().ok_or("找不到小程式資料夾")?.join(CHATS_DIR);
    // 同一秒按兩次：後面加上 -2、-3…
    let path = (1..100)
        .map(|n| if n == 1 { parent.join(&name) } else { parent.join(format!("{name}-{n}")) })
        .find(|candidate| !candidate.exists())
        .ok_or("對話資料夾太多了")?;
    std::fs::create_dir_all(&path).map_err(|e| format!("建立對話資料夾失敗：{e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

/// 在 parent 底下建一個新的專案資料夾並回傳完整路徑。name 只能是單一資料夾名稱（不能含路徑符號），已經存在就拒絕，免得蓋到別人的東西
#[tauri::command]
fn create_project_folder(parent: String, name: String) -> Result<String, String> {
    const FORBIDDEN: [char; 9] = ['\\', '/', ':', '*', '?', '"', '<', '>', '|'];
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." || name.ends_with('.') || name.contains(FORBIDDEN) {
        return Err("資料夾名稱不能空白，也不能含 \\ / : * ? \" < > | 這些符號".to_string());
    }
    let parent = std::path::PathBuf::from(parent);
    if !parent.is_dir() {
        return Err(format!("找不到上層資料夾：{}", parent.display()));
    }
    let path = parent.join(name);
    if path.exists() {
        return Err(format!("已經有「{name}」了，請換一個名稱或直接選它"));
    }
    std::fs::create_dir(&path).map_err(|e| format!("建立資料夾失敗：{e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

/// kind 是 "browser" 時開內建瀏覽器的角色，其他（含沒給）開 shell。
/// 回傳小程式資料夾：瀏覽器角色沒有專案資料夾，就在這裡開
#[tauri::command]
fn arm_shell_launch(kind: Option<String>) -> Result<String, String> {
    let dir = platform::app_dir().ok_or("找不到小程式資料夾")?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let content = match kind.as_deref() {
        Some(browser::LAUNCH_KIND) => format!("{now} {}", browser::LAUNCH_KIND),
        _ => now.to_string(),
    };
    std::fs::write(dir.join(SHELL_LAUNCH_FILE), content).map_err(|e| e.to_string())?;
    Ok(dir.to_string_lossy().into_owned())
}

fn write_file(path: &std::path::Path, content: &str) -> Option<()> {
    // 內容一樣就不重寫（am.mjs 有 1.2 MB，每次啟動都寫太浪費）
    if std::fs::read_to_string(path).is_ok_and(|old| old == content) {
        return Some(());
    }
    std::fs::create_dir_all(path.parent()?).ok()?;
    std::fs::write(path, content).ok()
}

/// 寫在 shim 資料夾（bin）的上一層，shim 用「自己所在資料夾/..」找到它們
fn write_claude_assets(app_dir: &std::path::Path) -> Option<()> {
    write_file(
        &app_dir.join(CLAUDE_SETTINGS_FILE),
        &claude_settings_json(saved_theme()),
    )?;
    let plugin_dir = app_dir.join(PLUGIN_DIR);
    PLUGIN_FILES
        .iter()
        .try_for_each(|(path, content)| write_file(&plugin_dir.join(path), content))?;
    // answer-me-with-html 的預設設定：頁面標題上方的「Generated by…」不要；使用者自己改過設定檔就不動它
    let am_config = pages::am_home(app_dir).join("config.json");
    if !am_config.exists() {
        write_file(&am_config, "{
  \"colophon\": false,
  \"update_check\": false
}
")?;
    }
    // hook 程式這時可能還沒放（第一次啟動）：先照現況寫，放好之後 plugin_hook::sync 會再寫一次
    write_file(
        &plugin_dir.join(plugin_hook::HOOKS_JSON_PATH),
        &plugin_hook::hooks_json(plugin_hook::binary_path(&plugin_dir).is_file()),
    )?;
    write_file(&plugin_dir.join(HTML_SKILL_PATH), &html_skill_md(is_html_proactive()))?;
    sync_coding_style_skill(&plugin_dir, is_coding_style_on())?;
    write_file(&plugin_dir.join(".mcp.json"), &plugin_mcp_json())
}

/// chrome-devtools 之外再加上自己的 pixel-agents-mcp（內建瀏覽器的 browser_* 工具）；找不到執行檔就只放 chrome-devtools
fn plugin_mcp_json() -> String {
    let Ok(mut config) = serde_json::from_str::<serde_json::Value>(PLUGIN_MCP_JSON) else {
        return PLUGIN_MCP_JSON.to_string();
    };
    if let Ok(path) = mcp_bridge::mcp_binary_path() {
        config["mcpServers"][mcp_bridge::MCP_SERVER_KEY] =
            serde_json::json!({ "command": path.to_string_lossy(), "args": [] });
    }
    config.to_string()
}

#[cfg(windows)]
mod platform {
    use win32job::{ExtendedLimitInfo, Job};

    /// Job 設了 kill-on-close：drop 或程式當掉時作業系統關閉 handle，整棵程序樹（終端機與裡面的 claude）一起結束
    pub struct ProcessTreeGuard {
        job: Job,
    }

    impl ProcessTreeGuard {
        /// 更新後重開：新的工坊是這個程序開的、也在 Job 裡，先拿掉 kill-on-close，它才不會跟著這個程序一起被結束。
        /// 終端機各自有自己的 Job（crates/server 的 terminal::process），照樣會收掉
        pub fn let_children_outlive(&self) -> Result<(), String> {
            self.job.set_extended_limit_info(&ExtendedLimitInfo::new()).map_err(|e| format!("解除 Job 設定失敗：{e}"))
        }
    }

    pub fn prepare() -> Result<ProcessTreeGuard, String> {
        let job = Job::create().map_err(|e| format!("建立 Job 失敗：{e}"))?;
        let mut info: ExtendedLimitInfo = job
            .query_extended_limit_info()
            .map_err(|e| format!("讀取 Job 設定失敗：{e}"))?;
        info.limit_kill_on_job_close();
        job.set_extended_limit_info(&info)
            .map_err(|e| format!("設定 Job 失敗：{e}"))?;
        // 把自己放進 Job，之後開的終端機與裡面的 claude 都會繼承，不會有指派前就生出孫程序的空窗
        job.assign_current_process()
            .map_err(|e| format!("加入 Job 失敗：{e}"))?;
        Ok(ProcessTreeGuard { job })
    }

    const SHIM_SOURCE: &str = "claude-shim.exe";

    pub fn app_dir() -> Option<std::path::PathBuf> {
        Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("pixel-agents-app"))
    }

    /// 繞過 pixel-agents 1.6 在 Windows 按「+」啟動失敗的問題（原因見 src/bin/claude-shim.rs）。
    /// node-pty 只檢查 PATH 裡有沒有完全同名的 `claude`，找到後 Windows 會補 .exe 執行，
    /// 所以同一個資料夾要有空檔 `claude` 加上轉接程式 `claude.exe`。
    /// 回傳該資料夾；轉接程式不在旁邊就回 None，只影響「+」，看板照常可用。
    fn prepare_claude_shim() -> Option<std::path::PathBuf> {
        let embedded = super::embedded_helpers::claude_shim();
        let source = std::env::current_exe().ok()?.parent()?.join(SHIM_SOURCE);
        if embedded.is_none() && !source.is_file() {
            return None;
        }
        let app_dir = app_dir()?;
        let dir = app_dir.join("bin");
        std::fs::create_dir_all(&dir).ok()?;
        // 寫不進去只是少了中文設定與 plugin，shim 找不到檔案就不帶對應參數
        let _ = super::write_claude_assets(&app_dir);
        let target = dir.join("claude.exe");
        // 上一個 agent 還開著時 claude.exe 被鎖住、寫入會失敗；沿用舊的那份即可
        let sync_result = match embedded {
            Some(bytes) => super::embedded_helpers::write_if_changed(&target, bytes).map(|_| ()),
            None => std::fs::copy(&source, &target).map(|_| ()),
        };
        if let Err(e) = &sync_result {
            eprintln!(
                "[claude-shim] 更新 {} 失敗，沿用現有檔案：{e}",
                target.display()
            );
        }
        if sync_result.is_err() && !target.is_file() {
            return None;
        }
        let marker = dir.join("claude");
        if !marker.is_file() {
            std::fs::write(&marker, b"").ok()?;
        }
        Some(dir)
    }

    /// server 開的終端機直接繼承工坊自己的 PATH，shim 資料夾要加在工坊自己身上（見 prepare_env_for_server）
    pub fn claude_shim_dir() -> Option<std::path::PathBuf> {
        prepare_claude_shim()
    }
}

#[cfg(unix)]
mod platform {
    /// unix 沒有 Job 可用：終端機子程序由 server 關閉時收（backend::shutdown），工坊被強制結束時可能殘留
    pub struct ProcessTreeGuard;

    impl ProcessTreeGuard {
        pub fn let_children_outlive(&self) -> Result<(), String> {
            Ok(())
        }
    }

    pub fn prepare() -> Result<ProcessTreeGuard, String> {
        Ok(ProcessTreeGuard)
    }

    /// 放在 PATH 最前面的 `claude`：從 PATH 找下一個真正的 claude，帶上小程式的設定與 plugin 再執行
    /// （跟 Windows 的 src/bin/claude-shim.rs 同一件事）
    const CLAUDE_SHIM_SCRIPT: &str = r#"#!/bin/sh
# Pixel Agents 小程式產生的轉接腳本：「+」開的 Claude 一律帶上 ../claude-settings.json 與 ../plugin
self_dir=$(cd "$(dirname "$0")" && pwd)
app_dir=$(dirname "$self_dir")
# 「開終端機」留下的記號（寫入時的秒數）：15 秒內有效、用一次就刪，改開使用者的 shell
marker="$app_dir/shell-launch"
if [ -f "$marker" ]; then
  armed=$(cat "$marker" 2>/dev/null)
  rm -f "$marker"
  kind=${armed#* }
  armed=${armed%% *}
  case "$armed" in ''|*[!0-9]*) armed=0 ;; esac
  if [ $(( $(date +%s) - armed )) -le 15 ]; then
    if [ "$kind" = "browser" ]; then
      echo "🌐 內建瀏覽器（網頁顯示在這個位置；關掉這個角色就關閉瀏覽器）"
      exec tail -f /dev/null
    fi
    exec "${SHELL:-/bin/zsh}" -l
  fi
fi
# IDE 連線（見 src/ide.rs，跟 Windows 的 claude-shim.rs 同一件事）：跟工坊要一個連接埠，Claude 就把工坊當 IDE，
# 「📁 檔案」檢視選的程式碼它看得到。設定裡關掉（ide-bridge 寫 0）或 2 秒內沒回就照原樣啟動。
# 用 $$ 當編號：Claude 是這個腳本的子程序，工坊從 Claude 往上找到這個 pid，把對話對到這條連線
ide_dir="$app_dir/ide"
if [ "$(cat "$app_dir/ide-bridge" 2>/dev/null)" != "0" ] && mkdir -p "$ide_dir" 2>/dev/null; then
  cwd_json=$(pwd -P | sed 's/\\/\\\\/g; s/"/\\"/g')
  printf '{"cwd":"%s"}' "$cwd_json" > "$ide_dir/request-$$.tmp" && mv "$ide_dir/request-$$.tmp" "$ide_dir/request-$$.json"
  tries=0
  while [ $tries -lt 40 ] && [ ! -f "$ide_dir/reply-$$.json" ]; do
    sleep 0.05
    tries=$((tries + 1))
  done
  if [ -f "$ide_dir/reply-$$.json" ]; then
    port=$(sed -n 's/.*"port":\([0-9][0-9]*\).*/\1/p' "$ide_dir/reply-$$.json")
    rm -f "$ide_dir/reply-$$.json"
    [ -n "$port" ] && export CLAUDE_CODE_SSE_PORT="$port"
  else
    rm -f "$ide_dir/request-$$.json"
  fi
fi
# PATH 都沒有才看 Claude Code 原生安裝的位置（跟 src/find_claude.rs 同一個順序）
search_path="$PATH:$HOME/.local/bin"
IFS=:
for dir in $search_path; do
  { [ -z "$dir" ] || [ "$dir" = "$self_dir" ]; } && continue
  if [ -f "$dir/claude" ] && [ -x "$dir/claude" ]; then
    unset IFS
    set -- --settings "$app_dir/claude-settings.json" --plugin-dir "$app_dir/plugin" "$@"
    # 不用 exec：Claude 結束（按兩次 Ctrl+C、/exit）後留在終端機，角色不會消失。
    # Ctrl+C 會送給整個前景程序群組：這個腳本自己要接住（trap 的處理函式不會被子程序繼承，Claude 照常收到）
    trap ':' INT
    "$dir/claude" "$@"
    trap - INT
    # 在下面開的 shell 裡又打 claude：結束就回到那個 shell，不要一層層疊
    [ -n "$PIXEL_AGENTS_SHIM_SHELL" ] && exit 0
    export PIXEL_AGENTS_SHIM_SHELL=1
    printf '\n── Claude 已結束，這裡是終端機。打 claude 可以重新開始，打 exit 關掉這個角色 ──\n\n'
    exec "${SHELL:-/bin/zsh}" -l
  fi
done
echo "找不到 claude：PATH 和 $HOME/.local/bin 都沒有。請先安裝 Claude Code，再重開工坊" >&2
exit 127
"#;

    pub fn app_dir() -> Option<std::path::PathBuf> {
        Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support/pixel-agents-app"))
    }

    /// 回傳 shim 資料夾；寫不進去就回 None，「+」照常啟動，只是少了中文設定與 plugin
    fn prepare_claude_shim() -> Option<std::path::PathBuf> {
        use std::os::unix::fs::PermissionsExt;
        let app_dir = app_dir()?;
        let dir = app_dir.join("bin");
        std::fs::create_dir_all(&dir).ok()?;
        super::write_claude_assets(&app_dir)?;
        let script = dir.join("claude");
        std::fs::write(&script, CLAUDE_SHIM_SCRIPT).ok()?;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).ok()?;
        Some(dir)
    }

    /// 同 Windows 版。從 Finder 開時的 PATH 由 prepare_env_for_server 先向 login shell 補齊（login_path.rs）
    pub fn claude_shim_dir() -> Option<std::path::PathBuf> {
        prepare_claude_shim()
    }
}

fn home_dir() -> PathBuf {
    std::env::home_dir().expect("找不到家目錄")
}

/// 當客戶端時用：開 server 的那個工坊（或舊版的 Node server）把 token 寫在 ~/.pixel-agents/standalone-token
fn read_token() -> Result<String, String> {
    let path = pixel_agents_server::core::paths::AppPaths::new(home_dir()).standalone_token_file();
    std::fs::read_to_string(&path)
        .map(|s| s.trim().to_owned())
        .map_err(|e| format!("讀不到 token（{}）：{e}", path.display()))
}

/// 內嵌終端機裡的 Claude 會繼承 server 的環境變數。從 Claude Code／VS Code 的終端機啟動本程式時會帶進
/// NO_COLOR（Claude 就不輸出顏色）、TERM_PROGRAM=vscode（Claude 以為自己在 VS Code 裡）這類值，先清掉。
const INHERITED_TERMINAL_VARS: [&str; 6] = [
    "NO_COLOR",
    "FORCE_COLOR",
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
];

/// server 的終端機直接繼承工坊自己的環境（crates/server 的 terminal::env 讀 std::env::vars()，沒有另外給環境的參數），
/// 所以要給 Claude 的那幾個值設在工坊自己身上。
/// 只在 main 一開頭、還沒開任何執行緒時呼叫：有別的執行緒在讀環境變數時改它不安全。
/// 副作用：工坊自己開的其他程式也會吃到這些值（例如 Git 面板產生 commit 訊息的 claude 會經過 claude-shim），
/// 見 docs/takeover-node-removal.md 第 3 節
fn prepare_env_for_server() {
    INHERITED_TERMINAL_VARS.iter().for_each(|name| std::env::remove_var(name));
    std::env::set_var("TERM", "xterm-256color");
    std::env::set_var("COLORTERM", "truecolor");
    // 讓終端機裡的 Claude 自動連上工作資料夾相符的 VS Code（跟 VS Code 內建終端機一樣看得到目前開的檔案和選取的行）
    std::env::set_var("CLAUDE_CODE_AUTO_CONNECT_IDE", "true");
    // Mac 從 Finder 開時 PATH 只有系統預設：向 login shell 問一次，claude、Homebrew、nvm 的路徑才找得到
    #[cfg(unix)]
    if let Some(login) = login_path::read() {
        let current = std::env::var("PATH").unwrap_or_default();
        std::env::set_var("PATH", login_path::merge(&login, &current));
    }
    let Some(shim_dir) = platform::claude_shim_dir() else {
        return;
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    match std::env::join_paths(std::iter::once(shim_dir).chain(std::env::split_paths(&path))) {
        Ok(joined) => std::env::set_var("PATH", joined),
        Err(e) => eprintln!("[backend] 沒辦法把 claude-shim 加進 PATH，「+」開的 Claude 不會帶工坊的設定：{e}"),
    }
}

/// pixel-agents 的 server 登記檔（記 PID 與 port）
fn record_points_at_port(record: &str, port: u16) -> bool {
    serde_json::from_str::<serde_json::Value>(record)
        .ok()
        .and_then(|value| value["port"].as_u64())
        .is_some_and(|recorded| recorded == u64::from(port))
}

/// pixel-agents 啟動時讀 ~/.pixel-agents/servers/<pid>-<port>.json（與舊的 server.json）：記的 PID 只要還活著，
/// 就「沿用」那個 server、自己不監聽。上次被強制結束或當機會留下登記檔，之後 Windows 把同一個 PID 給了不相干的程式，
/// 新的 server 就永遠不開 port，工坊卡在載入畫面。走到這裡代表入口沒人在聽，指向我們 server 那個埠的登記一定是過期的，先刪掉。
/// （以前的 Node 版會因此不開 port；內建 server 不沿用別人，但 hook 程式會照登記檔送事件，留著的過期登記若跟我們同埠，
/// 同一個事件會送兩次）
fn clear_stale_server_records(server_port: u16) {
    let root = home_dir().join(".pixel-agents");
    let registry = std::fs::read_dir(root.join("servers")).into_iter().flatten().flatten().map(|entry| entry.path());
    std::iter::once(root.join("server.json"))
        .chain(registry)
        .filter(|path| path.extension().is_some_and(|extension| extension == "json"))
        .filter(|path| std::fs::read_to_string(path).is_ok_and(|record| record_points_at_port(&record, server_port)))
        .for_each(|path| {
            let _ = std::fs::remove_file(path);
        });
}

/// 主視窗可以去的地方：啟動畫面（app 打包的 index.html，Windows 是 http(s)://tauri.localhost、Mac 是 tauri://localhost）
/// 與 pixel-agents 的頁面（127.0.0.1 的 PORT）。主視窗有開 shell、git、檔案等指令的權限（capabilities/remote-zoom.json），
/// 被導到別的本機服務或外部網站就等於把這些權限交出去
fn is_app_navigation(url: &Url) -> bool {
    match (url.scheme(), url.host_str(), url.port_or_known_default()) {
        ("tauri", Some("localhost"), _) => true,
        ("http" | "https", Some("tauri.localhost"), _) => true,
        ("http", Some("127.0.0.1"), Some(port)) => port == self::port(),
        ("about", _, _) => true,
        _ => false,
    }
}

fn office_url_for(token: &str) -> Result<Url, String> {
    Url::parse(&format!("http://127.0.0.1:{}/?token={token}", port())).map_err(|e| e.to_string())
}

fn show_error(window: &WebviewWindow, message: &str) {
    let js_string = serde_json::to_string(message).unwrap_or_default();
    let _ = window.eval(format!(
        "document.getElementById('msg').textContent = {js_string}"
    ));
}

/// 阻塞的工作（探埠、解壓縮、讀寫檔）丟到 spawn_blocking，不佔 async 的工作執行緒
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| format!("背景工作異常結束：{e}"))
}

/// 啟動頁（dist/index.html）最多等多久載入完：錯誤訊息是寫在它上面的
const BOOT_PAGE_WAIT: Duration = Duration::from_secs(10);

/// 開 server 之前、不需要視窗的準備：探埠（埠沒人聽時要等滿逾時）、解開內嵌套件、放 plugin 的 hook 程式
struct Prepared {
    state: backend::PortState,
    located: Result<backend::Located, String>,
    app_dir: Option<PathBuf>,
}

/// 跟建主視窗同時做（WebView2 建起來要幾百毫秒，主執行緒那段時間是空等）：視窗好了這些多半也好了。
/// 只到「看清楚埠上是誰、檔案放好」為止，不在這裡開 server：開了 server 就要馬上把工坊放進 Job（backend::start），
/// 而 Job 要在主視窗的 WebView2 程序開出來之後才建，否則瀏覽器程序會被關進 Job，
/// 開 server 的工坊一結束，跟它共用瀏覽器程序的其他工坊視窗（多開、quick-swap 的新版）會一起被收掉
async fn prepare_start() -> Result<Prepared, String> {
    let port = port();
    let app_dir = platform::app_dir();
    let for_probe = app_dir.clone();
    // 解開內嵌套件：自己開 server 要前端，當客戶端也要（plugin 的 hook 程式從這裡拿）
    let (state, located) = blocking(move || (backend::probe_port(port), backend::locate(for_probe.as_deref()))).await?;
    // plugin 的 hook 程式在導向主畫面前放好：頁面一開就可能接回對話、開出 Claude
    let hook_source = located.as_ref().ok().and_then(|located| backend::locate_hook(&located.layout()));
    if let Some(plugin_dir) = app_dir.as_ref().map(|dir| dir.join(PLUGIN_DIR)) {
        blocking(move || plugin_hook::sync(&plugin_dir, hook_source.as_deref())).await?;
    }
    Ok(Prepared { state, located, app_dir })
}

struct OpenOffice {
    window: WebviewWindow,
    /// 建視窗前就開始跑的 prepare_start
    preparing: tauri::async_runtime::JoinHandle<Result<Prepared, String>>,
    /// 主視窗每載入完一頁就收到一次（第一次是啟動頁）
    page_loaded: std::sync::mpsc::Receiver<()>,
}

/// 啟動主流程：埠上已經是工坊的 server 就當客戶端連過去，沒人在聽就自己開，被別的程式佔走就顯示原因
async fn open_office(OpenOffice { window, preparing, page_loaded }: OpenOffice) {
    let token = match preparing.await {
        Ok(Ok(prepared)) => connect_or_start(&window, prepared).await,
        Ok(Err(e)) => Err(e),
        Err(e) => Err(format!("啟動準備異常結束：{e}")),
    };
    match token.and_then(|token| office_url_for(&token)) {
        Ok(url) => {
            let _ = window.navigate(url);
        }
        Err(e) => {
            // 準備提早做之後，錯誤可能比啟動頁先好：等頁面載入完再寫，不然訊息會寫進還沒換上來的空白頁
            let _ = blocking(move || page_loaded.recv_timeout(BOOT_PAGE_WAIT)).await;
            show_error(&window, &e);
        }
    }
}

/// 回傳主畫面網址要帶的 token
async fn connect_or_start(window: &WebviewWindow, Prepared { state, located, app_dir }: Prepared) -> Result<String, String> {
    let port = port();
    match backend::plan_port(port, state) {
        backend::PortPlan::UseExisting => blocking(read_token).await?,
        backend::PortPlan::Refuse(reason) => Err(reason),
        backend::PortPlan::StartOwn => start_own_server(StartOwn { window, port, app_dir, located: located? }).await,
    }
}

struct StartOwn<'a> {
    window: &'a WebviewWindow,
    port: u16,
    app_dir: Option<PathBuf>,
    located: backend::Located,
}

async fn start_own_server(StartOwn { window, port, app_dir, located }: StartOwn<'_>) -> Result<String, String> {
    let files = backend::locate_files(&located.layout())?;
    blocking(move || clear_stale_server_records(port)).await?;
    let request = backend::EmbeddedStart { port, home: home_dir(), files };
    match backend::start(window.app_handle(), request).await {
        Ok(token) => {
            if let Some(app_dir) = app_dir {
                tauri::async_runtime::spawn_blocking(move || {
                    if !instances::others_alive() {
                        backend::remove_leftovers(&app_dir, &located);
                    }
                });
            }
            Ok(token)
        }
        // 跟同時開的另一個工坊搶埠輸了：它的 server 已經開好就改連它
        Err(e) => match blocking(move || backend::probe_port(port)).await? {
            backend::PortState::Workshop => blocking(read_token).await?,
            _ => Err(e),
        },
    }
}

// 開 server 的小程式關掉視窗後，多久看一次別的小程式關了沒
const OTHERS_POLL: Duration = Duration::from_secs(2);

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    // macOS 第一個選單固定是 App 選單；沒有 Edit 選單的話網頁裡的 Cmd+C／V 也會失效
    #[cfg(target_os = "macos")]
    {
        use tauri::menu::SubmenuBuilder;
        let app_menu = SubmenuBuilder::new(app, "工坊")
            .about(None)
            .separator()
            .hide()
            .hide_others()
            .separator()
            .quit()
            .build()?;
        let edit_menu = SubmenuBuilder::new(app, "編輯")
            .undo()
            .redo()
            .separator()
            .cut()
            .copy()
            .paste()
            .select_all()
            .build()?;
        return MenuBuilder::new(app)
            .items(&[&app_menu, &edit_menu])
            .build();
    }

    // Windows 不要選單列（功能都在頁面裡）；空選單建出來後在 setup 把它從視窗拿掉
    #[cfg(not(target_os = "macos"))]
    MenuBuilder::new(app).build()
}

/// 再開一個工坊視窗（Ctrl+Shift+N／設定面板）：同一支程式再跑一次。新的那個看到埠上已經是工坊的 server，
/// 就當客戶端連過去（backend::plan_port），看到的是同一批 agent（見 instances.rs）
#[tauri::command]
async fn open_new_window() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(exe).spawn().map(|_| ()).map_err(|e| format!("開不了新視窗：{e}"))
}

/// 開發版才有：專案資料夾（編譯時決定）。命令面板的「換成新版」「發版」只在開發版出現
fn dev_repo() -> Option<&'static str> {
    cfg!(debug_assertions).then_some(env!("CARGO_MANIFEST_DIR"))
}

/// 開發版命令面板的「換成新版」：在專案資料夾背景跑 scripts/quick-swap.ps1（編譯幾分鐘；編完後新版先開、舊版再關，session 不中斷）。
/// 腳本輸出寫在暫存資料夾的 quick-swap.log，回傳那個路徑給頁面顯示
#[tauri::command]
async fn dev_quick_swap() -> Result<String, String> {
    let repo = dev_repo().ok_or("只有開發版能用")?;
    let log = std::env::temp_dir().join("quick-swap.log");
    let file = std::fs::File::create(&log).map_err(|e| format!("開不了紀錄檔：{e}"))?;
    let stderr = file.try_clone().map_err(|e| e.to_string())?;
    std::process::Command::new("pwsh.exe")
        .args(["-NoProfile", "-File", "scripts/quick-swap.ps1"])
        .current_dir(repo)
        .stdout(file)
        .stderr(stderr)
        .spawn()
        .map_err(|e| format!("開不了 quick-swap：{e}"))?;
    Ok(log.display().to_string())
}

/// 設定面板顯示 Claude Desktop 的連線狀態
#[tauri::command]
fn claude_desktop_status() -> serde_json::Value {
    mcp_bridge::desktop_status()
}

/// 頁面「設定」面板裡的「安裝到 Claude Desktop」；結果文字由頁面顯示
#[tauri::command]
async fn install_claude_desktop_mcp() -> Result<String, String> {
    mcp_bridge::install_to_claude_desktop()
}

const MIN_PAGE_ZOOM: f64 = 0.5;
const MAX_PAGE_ZOOM: f64 = 3.0;

/// 整頁縮放：快捷鍵與 Ctrl＋滾輪在 page-zoom.js 處理，比例也由它記在 localStorage
#[tauri::command]
fn set_page_zoom(webview: tauri::Webview, factor: f64) -> Result<(), String> {
    webview
        .set_zoom(factor.clamp(MIN_PAGE_ZOOM, MAX_PAGE_ZOOM))
        .map_err(|e| e.to_string())
}

fn main() {
    // 正式版沒有主控台：先把 stderr 接起來，之後的錯誤才留得下來
    let captured = app_log::capture_stderr();
    // 在載入任何 DLL、開任何終端機之前
    pixel_agents_server::terminal::process::use_system_conpty();
    // 更新後重開：等舊的結束再開始（同樣會改環境變數，要在任何執行緒開起來之前）
    self_update::wait_for_previous();
    // 要在任何執行緒開起來之前改環境變數（見 prepare_env_for_server）
    prepare_env_for_server();
    if let Some(captured) = captured {
        app_log::start(captured);
    }
    tauri::Builder::default()
        // 自己開的 server 放這裡（當客戶端連別人的 server 時一直是空的）
        .manage(backend::EmbeddedServer::default())
        .invoke_handler(tauri::generate_handler![
            set_page_zoom,
            app_log::diagnostics_report,
            open_new_window,
            dev_quick_swap,
            recording_audio::recording_audio_settings,
            recording_audio::set_recording_audio_settings,
            set_theme,
            install_claude_desktop_mcp,
            claude_desktop_status,
            html_proactive,
            pick_html_template,
            pick_settings_file,
            html_template_applied,
            clear_html_template,
            set_html_proactive,
            coding_style,
            set_coding_style,
            advisor_mode,
            set_advisor_mode,
            ide::ide_bridge_enabled,
            ide::set_ide_bridge,
            ide::ide_selection,
            ide::ide_status,
            skills::skills_list,
            skills::skill_open,
            skills::skill_reveal,
            skills::skill_delete,
            weather::weather_locate,
            weather::weather_fetch,
            weather::weather_live_watch,
            weather::weather_live_current,
            weather::weather_search,
            pages::pages_list,
            pages::pages_find_projects,
            pages::page_read,
            pages::save_page_download,
            pages::page_open_external,
            pages::html_to_image_source,
            pages::page_delete,
            pages::pages_delete,
            pages::page_set_mark,
            pages::page_reveal,
            pages::copy_image_to_clipboard,
            arm_shell_launch,
            pick_folder,
            existing_directories,
            create_project_folder,
            create_chat_folder,
            character_maker::character_sheet,
            character_maker::character_head,
            character_maker::character_accept,
            character_maker::character_import,
            character_maker::character_export,
            chats::chat_list,
            chats::chat_move,
            chats::chat_delete,
            chats::chats_delete,
            chats::chat_set_pinned,
            file_drop::save_clipboard_image,
            file_drop::clipboard_text,
            chrome::chrome_status,
            chrome::chrome_open_setup,
            speech::speech_start,
            speech::speech_stop,
            file_drop::clipboard_set_text,
            shells::shell_open,
            shells::shell_write,
            shells::shell_resize,
            shells::shell_close,
            tunnels::tunnel_status,
            tunnels::tunnel_install,
            devtunnels::devtunnel_status,
            devtunnels::devtunnel_login_start,
            devtunnels::devtunnel_login_wait,
            devtunnels::devtunnel_login_cancel,
            devtunnels::devtunnel_logout,
            tunnels::tunnel_open,
            tunnels::page_share,
            tunnels::tunnel_close,
            tunnels::page_feedback_list,
            tunnels::page_feedback_remove,
            file_drop::clipboard_has_only_image,
            file_drop::clipboard_image_to_file,
            browser::browser_navigate,
            browser::browser_history,
            browser::browser_report, browser::browser_close, browser::browser_groups, browser::browser_tab_new_for, browser::browser_set_owner,
            browser::browser_pick, browser::browser_selection, browser::browser_capture, browser::browser_capture_region, browser::browser_prefer, browser::browser_sessions, downloads::download_reveal, browser::browser_tab_close, browser::browser_popout, browser::browser_popin, browser::browser_window_new_tab, browser::browser_history_panel, browser::browser_reopen_closed, browser_history::browser_history_list, browser_history::browser_history_clear, browser_history::browser_history_remove, browser_history::browser_history_exclude, browser_history::browser_history_include, browser::browser_switch_placement, browser::browser_toggle, browser::browser_dock_rect, browser::browser_dock_focus, browser::browser_dock_cover, browser::browser_placement_state, browser::browser_window_show, browser::browser_window_state, browser::browser_pop_send, browser::browser_pop_owner, browser::browser_pop_chat, browser::browser_pop_annotate, browser::browser_pop_annotating, browser::browser_describe_point, browser::browser_record_start, browser::browser_record_stop, recording::browser_record_status, browser::browser_countdown, claude_sessions::claude_live_sessions, claude_sessions::external_focus, claude_sessions::external_hosts, attention::attention_badge, attention::attention_show_main, attention::attention_bubble, attention::attention_bubble_detail, attention::attention_open, attention::attention_close, office_window::office_window_aspect,
            conversations::delete_conversation,
            git::git_status,
            git::git_repos,
            git::git_diff,
            git::git_log,
            git::git_branches,
            git::git_commit_files,
            git::git_commit_info,
            git::git_blame,
            git::git_rename_branch,
            git::git_commit_diff,
            git::git_diff_fold,
            git::git_commit_diff_fold,
            git::git_watch,
            files::files_list,
            files::files_list_many,
            files::files_read,
            files::files_highlight,
            files::files_mermaid_source,
            files::files_search,
            files::files_watch,
            files::files_delete,
            files::files_reveal,
            files::files_open_folder,
            files::files_sheet,
            git::git_stage,
            git::git_unstage,
            git::git_commit,
            git::conflict::git_conflict_view,
            git::conflict::git_conflict_resolve,
            git::conflict::git_conflict_take,
            git::conflict::git_operation_continue,
            git::conflict::git_operation_abort,
            git::git_pull,
            git::git_fetch,
            git::git_push,
            git::git_checkout,
            git::git_discard,
            git::git_restore_discarded,
            git::git_open_in_editor,
            git::git_commit_message,
            git::git_generate_message,
            security_reports::security_report_dir,
            notify::notify_agent,
            desktop_ops::desktop_confirm_settings,
            desktop_ops::image_preview,
            desktop_ops::recent_images,
            desktop_ops::set_desktop_confirm_settings,
            desktop_ops::agent_handoff_preview,
            desktop_ops::agent_message_preview,
            desktop_ops::agent_handoff_send, desktop_ops::claude_has_ended,
            desktop_ops::agent_relay,
            line::line_status,
            line::line_save_secrets,
            line::line_clear_secrets,
            line::line_set_enabled,
            line::line_set_project,
            line::line_bind_start,
            line::line_unbind,
            line::line_agent_waiting,
            line::line_guide_prepare,
            line::line_set_inbox_mode,
            line::line_inbox,
            line::line_inbox_remove,
            desktop_ops::agent_last_reply,
            activity::activity_overview,
            desktop_ops::agent_detail,
            git::worktree::worktree_create,
            git::worktree::worktree_available,
            git::setup::worktree_setup,
            git::setup::worktree_setup_cancel,
            git::worktree::worktree_info,
            git::worktree::worktree_merge,
            git::worktree::worktree_remove,
            git::worktree::worktree_discard,
            phone_push::phone_push_config,
            phone_push::phone_push_save,
            phone_push::phone_push_send,
            phone_push::phone_push_test,
            update_check::check_update,
            update_check::update_watch,
            update_check::open_update_page,
            self_update::update_install,
            self_update::update_restart,
            node_runtime::node_runtime_status,
            node_runtime::node_runtime_install,
            lan::lan_status,
            lan::lan_start,
            lan::lan_stop,
            lan::phone_camera_pending,
            lan::phone_camera_answer,
            lan::phone_camera_ended
        ])
        // 檔案拖進終端機：Tauri 攔下作業系統拖放，轉給頁面的 file-drop.js
        .on_webview_event(file_drop::on_webview_event)
        .register_uri_scheme_protocol(BACKGROUND_SCHEME, |_ctx, request| serve_background(request.uri().path()))
        .register_asynchronous_uri_scheme_protocol(files::pdf::SCHEME, |_ctx, request, responder| files::pdf::serve_async(request, responder))
        .register_asynchronous_uri_scheme_protocol(line::MEDIA_SCHEME, |_ctx, request, responder| line::serve_media(request, responder))
        .menu(build_menu)
        .on_window_event(webview_memory::on_window_event)
        .setup(|app| {
            instances::register();
            // 開 server 前的準備不需要視窗：先開始，跟下面建視窗同時進行
            let preparing = tauri::async_runtime::spawn(prepare_start());
            // 單檔版：MCP server 內嵌在主程式，先解出來，設定面板的「安裝到 Claude Desktop」才找得到
            #[cfg(windows)]
            if let Some(dir) = platform::app_dir() {
                embedded_helpers::extract_mcp_server(&dir);
            }
            // 沒聊過的空對話資料夾放太久就清掉
            std::thread::spawn(chats::cleanup_empty_chats);
            std::thread::spawn(line::images::prune_expired);
            std::thread::spawn(speech::trim_profile);
            // 一鍵更新換下來的舊執行檔
            std::thread::spawn(self_update::remove_retired);
            // 以前當機或被強制結束留下的 Dev Tunnels 通道（佔著帳號的 10 條名額）
            std::thread::spawn(devtunnels::clean_orphans);
            // LINE 遙控上次是開著的就接上（要跑 devtunnel、呼叫 LINE API，放背景）
            let for_line = app.handle().clone();
            std::thread::spawn(move || line::start_if_enabled(for_line));
            // 頁面資料夾有變動就通知主畫面（取代每 2 秒輪詢）
            pages::start_watch(app.handle().clone());
            // 「📁 檔案」檢視的選取要讓 Claude 知道：等 claude-shim 來要連接埠（ide.rs）
            ide::start();
            // 之前裝過 Claude Desktop 連線、但小程式搬了位置或換了版本：自動把路徑更新成現在的（Desktop 要重開才會生效）
            std::thread::spawn(|| {
                mcp_bridge::refresh_stale_install();
            });
            // 全局 BMAD（技能在 ~/.claude/skills、設定在 ~/_bmad）：這個版本還沒裝過就在背景裝，專案裡的檔案都不動
            if let Some(dir) = platform::app_dir() {
                std::thread::spawn(move || bmad::ensure_global(&dir));
            }
            // 內建瀏覽器的控制埠（給 pixel-agents-mcp）；開不起來只影響 agent 操作瀏覽器
            if let Some(dir) = platform::app_dir() {
                if let Err(e) = browser::start_control_server(app.handle().clone(), &dir) {
                    eprintln!("[browser] 控制埠開啟失敗：{e}");
                }
            }
            let (page_load_sender, page_loaded) = std::sync::mpsc::channel::<()>();
            let builder =
                WebviewWindowBuilder::new(app, MAIN_WINDOW, WebviewUrl::App("index.html".into()))
                    .title(MAIN_WINDOW_TITLE)
                    .inner_size(MAIN_WINDOW_SIZE.0, MAIN_WINDOW_SIZE.1)
                    // 預設佔滿桌面（還原時回到上面的大小）
                    .maximized(true)
                    // 主視窗帶著幾乎所有的高權限指令：只能停在 app 自己的頁面，不能被導到別的網址（見 is_app_navigation）
                    .on_navigation(is_app_navigation)
                    .on_new_window({
                        let app = app.handle().clone();
                        move |url, features| office_window::on_new_window(&app, url, features)
                    })
                    .on_page_load(move |_, payload| {
                        if payload.event() == tauri::webview::PageLoadEvent::Finished {
                            // 收的那頭（open_office）結束後就沒人收了，送不出去是正常的
                            let _ = page_load_sender.send(());
                        }
                    })
                    // agent-info.js 要最先跑：它包住 WebSocket，其他腳本也會用到它提供的 agent 資訊
                    .initialization_script(include_str!("ticker.js"))
                    .initialization_script(include_str!("agent-info.js"))
                    // 主題要在其他腳本前套上，畫面才不會先閃一下預設色
                    .initialization_script(format!(
                        "window.__PA_THEME={};",
                        serde_json::to_string(saved_theme()).unwrap_or_default()
                    ))
                    .initialization_script(include_str!("theme.js"))
                    .initialization_script(format!("window.__PA_DEV_REPO={};", serde_json::to_string(&dev_repo()).unwrap_or_default()))
                    // 工坊自己的版本（右下角的 v1.x 是 pixel-agents 的版本，update-check.js 用這個標清楚）
                    .initialization_script(format!("window.__PA_APP_VERSION={};", serde_json::to_string(env!("CARGO_PKG_VERSION")).unwrap_or_default()))
                    // 共用介面元件（彈窗、按鈕、勾選列），要在其他功能腳本之前
                    .initialization_script(include_str!("ui-kit.js"))
                    .initialization_script(include_str!("scrollbar.js"))
                    .initialization_script(include_str!("space-pan.js"))
                    .initialization_script(include_str!("terminal.js"))
                    .initialization_script(include_str!("terminal-weather.js"))
                    .initialization_script(include_str!("weather-live.js"))
                    .initialization_script(include_str!("terminal-bg.js"))
                    .initialization_script(include_str!("agent-status.js"))
                    .initialization_script(include_str!("pets.js"))
                    // 辦公室小互動：角色碎念與小動作、節慶佈置、丟球（計算與台詞在 calc，要先載入）
                    .initialization_script(include_str!("office-fun-calc.js"))
                    .initialization_script(include_str!("office-fun.js"))
                    .initialization_script(include_str!("office-fun-editor.js"))
                    .initialization_script(include_str!("office-fun-preview.js"))
                    .initialization_script(include_str!("office-actions.js"))
                    .initialization_script(include_str!("character-image-calc.js"))
                    .initialization_script(include_str!("character-maker.js"))
                    .initialization_script(include_str!("office-decor.js"))
                    .initialization_script(include_str!("office-ball.js"))
                    // 終端機頭像的表情與摸頭（terminal.js 畫好頭像後叫它；台詞與開關借 office-fun 的）
                    .initialization_script(include_str!("avatar-mood-calc.js"))
                    .initialization_script(include_str!("avatar-mood.js"))
                    .initialization_script(include_str!("agent-control.js"))
                    .initialization_script(include_str!("folder-picker.js"))
                    // 截圖標註（Snipaste 式）：內建瀏覽器與頁面面板的 ✂ 共用
                    .initialization_script(include_str!("annotator.js"))
                    .initialization_script(include_str!("browser-select.js"))
                    .initialization_script(include_str!("browser.js"))
                    .initialization_script(include_str!("git-calc.js"))
                    .initialization_script(include_str!("git-style.js"))
                    .initialization_script(include_str!("git-menu.js"))
                    .initialization_script(include_str!("git-files.js"))
                    .initialization_script(include_str!("diff-review.js"))
                    .initialization_script(include_str!("diff-comments.js"))
                    // 語音辨識改由背景的 Edge 負責（內嵌 WebView2 連不上微軟的語音服務）：要排在用到辨識的腳本（page-view、voice-field、voice-input）之前
                    .initialization_script(include_str!("speech-native.js"))
                    .initialization_script(include_str!("page-bridge.js"))
                    .initialization_script(include_str!("page-view.js"))
                    .initialization_script(include_str!("card-badges.js"))
                    .initialization_script(include_str!("dock-drag.js"))
                    .initialization_script(include_str!("share-panel.js"))
                    .initialization_script(include_str!("shell-panel.js"))
                    .initialization_script(include_str!("git-dock.js"))
                    .initialization_script(include_str!("skills-panel.js"))
                    .initialization_script(include_str!("security-check.js"))
                    .initialization_script(include_str!("git.js"))
                    .initialization_script(include_str!("page-links.js"))
                    .initialization_script(include_str!("voice-field.js"))
                    .initialization_script(include_str!("drag-lift.js"))
                    .initialization_script(include_str!("voice-input.js"))
                    .initialization_script(include_str!("conversation-delete.js"))
                    .initialization_script(include_str!("external-agents.js"))
                    .initialization_script(include_str!("folder-name.js"))
                    .initialization_script(include_str!("shell-terminal.js"))
                    .initialization_script(include_str!("chat-tools.js"))
                    .initialization_script(include_str!("session-restore.js"))
                    .initialization_script(include_str!("settings-backup.js"))
                    .initialization_script(include_str!("settings-integration.js"))
                    .initialization_script(include_str!("file-drop.js"))
                    .initialization_script(include_str!("notify.js"))
                    .initialization_script(include_str!("card-callout.js"))
                    .initialization_script(include_str!("image-gallery.js"))
                    .initialization_script(include_str!("agent-images.js"))
                    .initialization_script(include_str!("desktop-ops.js"))
                    .initialization_script(include_str!("inbox.js"))
                    .initialization_script(include_str!("line.js"))
                    .initialization_script(include_str!("agent-handoff.js"))
                    .initialization_script(include_str!("agent-link.js"))
                    .initialization_script(include_str!("page-zoom.js"))
                    .initialization_script(include_str!("worktree.js"))
                    .initialization_script(include_str!("lan.js"))
                    .initialization_script(include_str!("desktop-panel.js"))
                    .initialization_script(include_str!("update-check.js"))
                    .initialization_script(include_str!("node-runtime.js"))
                    .initialization_script(include_str!("phone-push.js"))
                    .initialization_script(include_str!("phone-clip.js"))
                    .initialization_script(include_str!("phone-camera.js"))
                    .initialization_script(include_str!("window-title.js"))
                    .initialization_script(include_str!("command-palette.js"));
            // Windows：Tauri 的拖放攔截只認一般檔案，VS Code 拖出來的會被擋掉；改讓網頁自己收，
            // 檔案總管拖進來的檔案物件再由 file_drop 換回真實路徑。Mac 維持 Tauri 攔截（Finder 拿得到路徑）
            #[cfg(windows)]
            let builder = builder.disable_drag_drop_handler();
            // 開發版的 CDP 除錯埠（dev_cdp.rs）
            #[cfg(windows)]
            let builder = match crate::dev_cdp::browser_args() {
                Some(args) => builder.additional_browser_args(&args),
                None => builder,
            };
            // 開發版開在背景：先隱藏著建，建好再顯示在所有視窗後面（first_show::show_behind）。
            // 不設最大化：視窗是我們自己顯示的，不經過 tao 的顯示流程；下面已經用整個工作區的大小建立，看起來一樣
            #[cfg(windows)]
            let opens_in_background = dev_cdp::opens_in_background();
            #[cfg(windows)]
            let builder = if opens_in_background { builder.visible(false).maximized(false).focused(false) } else { builder };
            // 一開始就用整個工作區的大小建立，出現時才不會先小後大閃一下
            #[cfg(windows)]
            let monitor = app.primary_monitor().ok().flatten();
            #[cfg(windows)]
            let builder = match monitor.as_ref().map(first_show::full_bounds) {
                Some(bounds) => builder.position(bounds.x, bounds.y).inner_size(bounds.width, bounds.height),
                None => builder,
            };
            let window = match builder.build() {
                Ok(window) => window,
                Err(e) => {
                    // 上一個工坊的 WebView2 還沒收完就等一下再開；能再試的話不會回來
                    webview_busy::retry_later(&e);
                    return Err(e.into());
                }
            };
            // Windows 沒有選單列（功能都在頁面裡）：把 build_menu 建的空選單從視窗拿掉
            #[cfg(not(target_os = "macos"))]
            let _ = window.remove_menu();
            // 開在背景時沒有最大化，不必補還原大小；而且補的那一步（SetWindowPlacement）會把視窗顯示出來、帶到前面
            #[cfg(windows)]
            match &monitor {
                _ if opens_in_background => first_show::show_behind(&window),
                Some(monitor) => first_show::set_restored_size(&window, monitor, MAIN_WINDOW_SIZE),
                None => {}
            }
            #[cfg(windows)]
            file_drop::listen_dropped_file_paths(&window);
            #[cfg(windows)]
            terminal_key::listen(&window);
            let for_close = window.app_handle().clone();
            window.on_window_event(move |event| {
                if let WindowEvent::Destroyed = event {
                    browser::close_with_main(&for_close);
                    office_window::close(&for_close);
                }
            });
            webview_memory::lower_if_left_in_background(app.handle());
            tauri::async_runtime::spawn(open_office(OpenOffice { window, preparing, page_loaded }));
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Tauri 啟動失敗")
        .run(|app, event| {
            // 多開（instances.rs）：server 是這個小程式開的、還有別的小程式在用它，就先不結束（視窗已關、在背景等），
            // 公開網址先關掉；等別的都關了再結束（app.exit 帶 code，不會再進這裡）
            if let RunEvent::ExitRequested { api, code: None, .. } = &event {
                if backend::is_running(app) && instances::others_alive() {
                    api.prevent_exit();
                    // 視窗都關了就不該還有人能從外面連進來：公開網址、手機連線、LINE、IDE 橋接一起關
                    tunnels::close_all();
                    lan::shutdown();
                    line::shutdown();
                    ide::shutdown();
                    let app = app.clone();
                    thread::spawn(move || {
                        while instances::others_alive() {
                            thread::sleep(OTHERS_POLL);
                        }
                        app.exit(0);
                    });
                }
            }
            if let RunEvent::Exit = event {
                instances::unregister();
                // 公開網址不留在外面
                tunnels::close_all();
                lan::shutdown();
                line::shutdown();
                ide::shutdown();
                // 自己開的 server：等終端機結束、刪登記檔，最多 backend::SHUTDOWN_LIMIT
                backend::shutdown(app);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// crates/server 在編譯時讀 .cargo/config.toml 的 PIXEL_AGENTS_VERSION 當前端版本（接口的 getState().version），
    /// 要跟前端自己的版本一致
    #[test]
    fn shown_pixel_agents_version_matches_the_frontend() {
        let package = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("frontend").join("package.json");
        let text = std::fs::read_to_string(&package).expect("frontend/package.json 要在");
        let manifest: serde_json::Value = serde_json::from_str(&text).expect("package.json 要是合法的 JSON");
        assert_eq!(option_env!("PIXEL_AGENTS_VERSION"), manifest["version"].as_str());
    }

    /// 啟動畫面分三段（工坊的啟動頁、前端的 index.html、LoadingScene）畫同一張場景圖；
    /// 兩邊各放一份檔案，內容不一樣的話切換時畫面會跳一下
    #[test]
    fn boot_page_and_frontend_show_the_same_loading_scene() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let boot = std::fs::read(root.join("dist").join("loading-scene.png")).expect("dist/loading-scene.png 要在");
        let frontend = std::fs::read(root.join("frontend").join("webview-ui").join("public").join("loading-scene.png")).expect("前端的 loading-scene.png 要在");
        assert!(boot == frontend, "兩張 loading-scene.png 要是同一個檔");
    }

    /// Claude 主題跟著小程式主題：淡色→light、Dracula→dark-ansi（吃終端機的 16 色），其他深色不指定
    #[test]
    fn permission_path_is_absolute_for_claude_rules() {
        assert_eq!(permission_path(r"C:\Users\me\plugin"), "//c/Users/me/plugin");
        assert_eq!(permission_path("/Users/me/plugin"), "//Users/me/plugin");
    }

    #[test]
    fn claude_theme_follows_app_theme() {
        assert_eq!(claude_theme_of("latte"), Some("light"));
        assert_eq!(claude_theme_of("dracula"), Some("dark-ansi"));
        assert_eq!(claude_theme_of("purple"), None);
    }

    #[test]
    fn server_record_is_stale_only_when_it_points_at_our_port() {
        assert!(record_points_at_port(r#"{ "port": 3100, "pid": 38932 }"#, 3100));
        assert!(!record_points_at_port(r#"{ "port": 3200, "pid": 1 }"#, 3100));
        assert!(!record_points_at_port("not json", 3100));
        assert!(!record_points_at_port(r#"{ "pid": 1 }"#, 3100));
    }

    #[test]
    fn main_window_only_navigates_to_app_pages() {
        // 埠跟著建置走（測試是開發版的埠），所以用 app_port 組，不寫死
        let app_page = format!("http://127.0.0.1:{}/?token=x", app_port::port());
        ["http://tauri.localhost/index.html", "https://tauri.localhost/", "tauri://localhost/index.html", app_page.as_str(), "about:blank"]
            .iter()
            .for_each(|url| assert!(is_app_navigation(&url.parse().unwrap()), "{url} should be allowed"));
        ["http://127.0.0.1:5173/", "http://127.0.0.1/", "http://localhost:3100/", "https://example.com/", "file:///C:/Windows/win.ini", "https://evil.example/tauri.localhost"]
            .iter()
            .for_each(|url| assert!(!is_app_navigation(&url.parse().unwrap()), "{url} should be blocked"));
    }
}
