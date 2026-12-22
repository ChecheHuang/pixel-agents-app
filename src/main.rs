// release 版不跳黑色主控台視窗
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_port;
// 暫時的切換：PIXEL_AGENTS_BACKEND=rust 改用程序內的 Rust server（驗證完就刪 Node，見 docs/takeover-node-removal.md）
mod backend;
mod bmad;
mod bundled_archive;
mod chats;
mod claude_sessions;
mod desktop_capture;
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
mod runtime;
mod file_drop;
mod files;
mod gateway;
mod git;
// 信封（Sender、envelope）只有 pixel-agents-mcp 用
#[allow(dead_code)]
mod handoff;
mod ide;
mod mcp_bridge;
mod notify;
mod page_notice;
mod pages;
mod recording;
mod recording_audio;
mod shells;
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
mod update_check;
mod phone_push;
mod lan_tls;
mod port_proxy;
mod instances;
mod weather;
mod webview_memory;
mod skills;

use std::{
    net::{SocketAddr, TcpStream},
    path::PathBuf,
    process::{Child, Stdio},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use tauri::{
    menu::{Menu, MenuBuilder},
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

/// 對外的埠：3100，開發版可用 PIXEL_AGENTS_APP_PORT 改（app_port.rs，pixel-agents-mcp 讀同一份）
fn port() -> u16 {
    app_port::port()
}
/// pixel-agents 的 Node server 實際聽的埠：對外的 3100 由工坊自己的入口（gateway.rs）接，再轉給它。
/// 固定加一個數字，重開後才認得出上次留下的登記檔
const NODE_PORT_OFFSET: u16 = 10_000;
fn node_port() -> u16 {
    port() + NODE_PORT_OFFSET
}
const STARTUP_TIMEOUT: Duration = Duration::from_secs(90);
const PROBE_INTERVAL: Duration = Duration::from_millis(300);
const PROBE_TIMEOUT: Duration = Duration::from_millis(200);
const MAIN_WINDOW: &str = "main";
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
/// 設定面板「省額度模式」存檔：開著時新開的 agent 主模型用 Sonnet，卡住時請教 Opus（Claude Code 的 advisor，需要 v2.1.260 以上）
const ADVISOR_MODE_FILE: &str = "advisor-mode";
const ADVISOR_MAIN_MODEL: &str = "sonnet";
const ADVISOR_MODEL: &str = "opus";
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
        settings["advisorModel"] = serde_json::json!(ADVISOR_MODEL);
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
const PLUGIN_FILES: [(&str, &str); 18] = [
    (".claude-plugin/plugin.json", include_str!("../plugin/.claude-plugin/plugin.json")),
    ("hooks/hooks.json", include_str!("../plugin/hooks/hooks.json")),
    ("hooks/zh-tw-context.js", include_str!("../plugin/hooks/zh-tw-context.js")),
    ("hooks/trim-build-output.js", include_str!("../plugin/hooks/trim-build-output.js")),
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

/// 自己開的 server；程式結束時 drop 它來收掉整棵 node 程序樹
static OWNED_SERVER: Mutex<Option<OwnedServer>> = Mutex::new(None);

#[cfg(windows)]
mod platform {
    use std::{os::windows::process::CommandExt, process::Command};
    use win32job::{ExtendedLimitInfo, Job};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Job 設了 kill-on-close：drop 或程式當掉時作業系統關閉 handle，整棵程序樹一起結束
    pub struct ProcessTreeGuard {
        _job: Job,
    }

    pub fn prepare() -> Result<ProcessTreeGuard, String> {
        let job = Job::create().map_err(|e| format!("建立 Job 失敗：{e}"))?;
        let mut info: ExtendedLimitInfo = job
            .query_extended_limit_info()
            .map_err(|e| format!("讀取 Job 設定失敗：{e}"))?;
        info.limit_kill_on_job_close();
        job.set_extended_limit_info(&info)
            .map_err(|e| format!("設定 Job 失敗：{e}"))?;
        // 把自己放進 Job，之後產生的 cmd → npx → node 都會繼承，不會有指派前就生出孫程序的空窗
        job.assign_current_process()
            .map_err(|e| format!("加入 Job 失敗：{e}"))?;
        Ok(ProcessTreeGuard { _job: job })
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

    /// 內建 server 用：它開的終端機直接繼承工坊自己的 PATH，shim 資料夾要加在工坊自己身上（見 prepare_env_for_embedded_server）
    pub fn claude_shim_dir() -> Option<std::path::PathBuf> {
        prepare_claude_shim()
    }

    /// 把這些資料夾放到 command 的 PATH 最前面（排在前面的優先）
    fn prepend_path(command: &mut Command, dirs: impl IntoIterator<Item = std::path::PathBuf>) {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let joined = std::env::join_paths(dirs.into_iter().chain(std::env::split_paths(&path)));
        if let Ok(joined) = joined {
            command.env("PATH", joined);
        }
    }

    /// tool：npx、npm、node（npm／npx 是 .cmd，要經 cmd 才跑得起來）
    pub fn node_tool_command(tool: &str, args: &[String]) -> Command {
        let mut command = Command::new("cmd");
        command
            .args(["/c", tool])
            .args(args)
            .creation_flags(CREATE_NO_WINDOW);
        prepend_path(&mut command, prepare_claude_shim());
        command
    }

    /// 用內附的 node 直接執行（不經 cmd）。內附 node 所在資料夾也放進 PATH，終端機裡的 hook 與 `node ...` 才找得到
    pub fn bundled_node_command(runtime: &super::runtime::Runtime, args: &[String]) -> Command {
        let mut command = Command::new(runtime.node());
        command.args(args).creation_flags(CREATE_NO_WINDOW);
        prepend_path(
            &mut command,
            prepare_claude_shim().into_iter().chain([runtime.bin_dir().to_path_buf()]),
        );
        command
    }

    pub fn on_spawned(_guard: &ProcessTreeGuard, _pid: u32) {}
}

#[cfg(unix)]
mod platform {
    use std::{os::unix::process::CommandExt, process::Command};

    /// 子程序自成一個程序群組，drop 時對整組送 SIGTERM。
    /// 跟 Windows 不同：本程式被強制結束時收不到，node 會殘留；下次啟動會偵測到 port 被佔用而直接沿用
    pub struct ProcessTreeGuard {
        pgid: std::sync::atomic::AtomicI32,
    }

    impl Drop for ProcessTreeGuard {
        fn drop(&mut self) {
            let pgid = self.pgid.load(std::sync::atomic::Ordering::SeqCst);
            if pgid > 0 {
                unsafe {
                    libc::killpg(pgid, libc::SIGTERM);
                }
            }
        }
    }

    pub fn prepare() -> Result<ProcessTreeGuard, String> {
        Ok(ProcessTreeGuard {
            pgid: std::sync::atomic::AtomicI32::new(0),
        })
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
IFS=:
for dir in $PATH; do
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
echo "找不到 claude：請確認已安裝 Claude Code，且 claude 在 PATH 上" >&2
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

    /// 內建 server 用（同 Windows 版）。注意：不經 login shell，從 Finder 開時 PATH 沒有使用者 shell 設定裡的路徑
    pub fn claude_shim_dir() -> Option<std::path::PathBuf> {
        prepare_claude_shim()
    }

    /// 單引號包起來給 sh；路徑裡有空白（Application Support）
    fn shell_quote(text: &str) -> String {
        format!("'{}'", text.replace('\'', r"'\''"))
    }

    /// 從 Finder／Dock 開的 app 不會載入使用者 shell 的 PATH（nvm、Homebrew 的 node 會找不到），所以走 login shell。
    /// shim 資料夾要在 login shell 載入設定之後才加到 PATH 最前面，不然 path_helper 會把它排到後面
    /// tool：npx、npm、node。參數一律加引號（小程式資料夾在 Application Support，路徑有空白）
    pub fn node_tool_command(tool: &str, args: &[String]) -> Command {
        login_shell_command(&LoginShellCommand { program: tool, args, extra_path_dirs: &[] })
    }

    /// 用內附的 node 執行。內附 node 所在資料夾也放進 PATH，終端機裡的 hook 與 `node ...` 才找得到；
    /// 仍走 login shell，這樣使用者 shell 設定裡的 PATH（找得到 claude）照樣載入
    pub fn bundled_node_command(runtime: &super::runtime::Runtime, args: &[String]) -> Command {
        login_shell_command(&LoginShellCommand {
            program: &shell_quote(&runtime.node().to_string_lossy()),
            args,
            extra_path_dirs: &[runtime.bin_dir().to_path_buf()],
        })
    }

    struct LoginShellCommand<'a> {
        /// 已經是 shell 能直接吃的字串（路徑有空白時呼叫端要先加引號）
        program: &'a str,
        args: &'a [String],
        extra_path_dirs: &'a [std::path::PathBuf],
    }

    fn login_shell_command(spec: &LoginShellCommand) -> Command {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        let path_dirs: Vec<String> = prepare_claude_shim()
            .iter()
            .chain(spec.extra_path_dirs)
            .map(|dir| shell_quote(&dir.to_string_lossy()))
            .collect();
        let prepend_path = if path_dirs.is_empty() {
            String::new()
        } else {
            format!("export PATH={}:\"$PATH\"; ", path_dirs.join(":"))
        };
        let quoted: Vec<String> = spec.args.iter().map(|arg| shell_quote(arg)).collect();
        let mut command = Command::new(shell);
        command
            .args(["-lc", &format!("{prepend_path}exec {} {}", spec.program, quoted.join(" "))])
            .process_group(0);
        command
    }

    pub fn on_spawned(guard: &ProcessTreeGuard, pid: u32) {
        // process_group(0) 讓群組 id 等於子程序 pid
        guard
            .pgid
            .store(pid as i32, std::sync::atomic::Ordering::SeqCst);
    }
}

struct OwnedServer {
    child: Child,
    // 宣告在 child 之後：drop 時先放掉 child 再收程序樹
    _guard: platform::ProcessTreeGuard,
}

fn server_addr() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port()))
}

fn is_server_up() -> bool {
    TcpStream::connect_timeout(&server_addr(), PROBE_TIMEOUT).is_ok()
}

fn is_node_up() -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], node_port())), PROBE_TIMEOUT).is_ok()
}

fn home_dir() -> PathBuf {
    std::env::home_dir().expect("找不到家目錄")
}

fn read_token() -> Result<String, String> {
    let path = home_dir().join(".pixel-agents").join("standalone-token");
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

/// 內建 server 的終端機直接繼承工坊自己的環境（crates/server 的 terminal::env 讀 std::env::vars()，沒有另外給環境的參數），
/// 所以 spawn_server 設在 node 子程序上的那幾個值，改設在自己身上。
/// 只在 main 一開頭、還沒開任何執行緒時呼叫：有別的執行緒在讀環境變數時改它不安全。
/// 副作用：工坊自己開的其他程式也會吃到這些值（例如 Git 面板產生 commit 訊息的 claude 會經過 claude-shim），
/// 見 docs/takeover-node-removal.md 第 3 節
fn prepare_env_for_embedded_server() {
    INHERITED_TERMINAL_VARS.iter().for_each(|name| std::env::remove_var(name));
    std::env::set_var("TERM", "xterm-256color");
    std::env::set_var("COLORTERM", "truecolor");
    std::env::set_var("CLAUDE_CODE_AUTO_CONNECT_IDE", "true");
    let Some(shim_dir) = platform::claude_shim_dir() else {
        return;
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    match std::env::join_paths(std::iter::once(shim_dir).chain(std::env::split_paths(&path))) {
        Ok(joined) => std::env::set_var("PATH", joined),
        Err(e) => eprintln!("[backend] 沒辦法把 claude-shim 加進 PATH，「+」開的 Claude 不會帶工坊的設定：{e}"),
    }
}

/// pixel-agents 固定版本：工坊依賴它內部的寫法，換版本要先一起測過再改這裡。
/// 用的是自己的 fork（官方版＋給工坊用的接口 window.__pixelAgents），版本號是「官方版本-workshop.第幾版」
const PIXEL_AGENTS_VERSION: &str = "1.6.0-workshop.3";
/// fork 每一版打包好的 .tgz 放在它的 GitHub Release；{version} 換成上面的版本（scripts/build-runtime.py 也讀這兩行）
const PIXEL_AGENTS_PACKAGE: &str = "https://github.com/ChecheHuang/pixel-agents/releases/download/v{version}/pixel-agents-{version}.tgz";

/// 給 npm／npx 的套件位置
fn pixel_agents_package() -> String {
    PIXEL_AGENTS_PACKAGE.replace("{version}", PIXEL_AGENTS_VERSION)
}
/// 小程式資料夾裡放 pixel-agents 的地方；裝的時候先放 SERVER_STAGING_DIR，裝好才換過來，中途被關掉也不會留下半套
const SERVER_DIR: &str = "server";
const SERVER_STAGING_DIR: &str = "server-installing";

/// 小程式資料夾裡裝好、版本也對的 pixel-agents 的 cli.js
fn installed_server_cli() -> Option<PathBuf> {
    let package = platform::app_dir()?.join(SERVER_DIR).join("node_modules").join("pixel-agents");
    let manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(package.join("package.json")).ok()?).ok()?;
    let cli = package.join("dist").join("cli.js");
    (manifest["version"] == PIXEL_AGENTS_VERSION && cli.is_file()).then_some(cli)
}

/// 開發版直接跑子模組 pixel-agents/ 建好的 cli.js：改了 fork 只要在那裡 `npm run build:extension`／`build:webview`，
/// 不必打包、發 Release、改版本常數。沒建過（沒有 dist）就回 None，照舊用裝好的或 npx
fn local_fork_cli() -> Option<PathBuf> {
    let cli = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("pixel-agents").join("dist").join("cli.js");
    (cfg!(debug_assertions) && cli.is_file()).then_some(cli)
}

/// 背景把固定版本裝進小程式資料夾，下次開就直接用 node 跑；裝不起來只是下次還是走 npx
fn install_server_in_background() {
    let Some(app_dir) = platform::app_dir() else {
        return;
    };
    thread::spawn(move || {
        let staging = app_dir.join(SERVER_STAGING_DIR);
        let _ = std::fs::remove_dir_all(&staging);
        if let Err(e) = std::fs::create_dir_all(&staging) {
            return eprintln!("[server] 建立安裝資料夾失敗：{e}");
        }
        let args = [
            "install".to_string(),
            pixel_agents_package(),
            "--prefix".to_string(),
            staging.to_string_lossy().into_owned(),
            "--no-audit".to_string(),
            "--no-fund".to_string(),
            "--loglevel=error".to_string(),
        ];
        let status = platform::node_tool_command("npm", &args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if !matches!(status, Ok(ref s) if s.success()) {
            let _ = std::fs::remove_dir_all(&staging);
            return eprintln!("[server] 安裝 pixel-agents {PIXEL_AGENTS_VERSION} 失敗：{status:?}");
        }
        let target = app_dir.join(SERVER_DIR);
        let _ = std::fs::remove_dir_all(&target);
        if let Err(e) = std::fs::rename(&staging, &target) {
            eprintln!("[server] 換上新裝的 pixel-agents 失敗：{e}");
        }
    });
}

/// 內附的 runtime（第一次啟動要解壓縮，約幾秒）；沒內附或解壓縮失敗回 None，呼叫端退回系統的 node
fn bundled_runtime() -> Option<runtime::Runtime> {
    let app_dir = platform::app_dir()?;
    runtime::prepare(&app_dir).unwrap_or_else(|e| {
        eprintln!("[runtime] 內附的執行環境準備失敗，改用系統的 Node.js：{e}");
        None
    })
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
/// server_port：Node 是內部埠（node_port）；內建 server 直接聽對外的埠。內建 server 不沿用別人，但 hook 程式會照登記檔
/// 送事件，留著的過期登記若跟我們同埠，同一個事件會送兩次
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

fn spawn_server() -> Result<OwnedServer, String> {
    clear_stale_server_records(node_port());
    // 先佔住入口再開 server：埠被別的程式佔走時馬上知道，不用等 server 起來
    gateway::start(gateway::Ports { listen: port(), upstream: node_port() })?;
    let guard = platform::prepare()?;
    let port = node_port().to_string();
    // 發布版內附 Node.js 與 pixel-agents：一律用內附的，使用者不用裝 Node，也不受他自己的 Node 版本影響。
    // 開發版沒內附（或解壓縮失敗）就退回系統的 node：裝好了直接用 node 跑（省掉 npx 找套件、查版本，約快 0.6 秒），
    // 還沒裝就這次走 npx，背景裝好給下次用。
    // npx 這條要給 fork 的套件位置（只寫 pixel-agents 會裝到官方版，沒有工坊用的接口）；只有還沒裝好的那一次會走到
    let bundled = bundled_runtime();
    let installed = if bundled.is_some() { None } else { local_fork_cli().or_else(installed_server_cli) };
    let mut command = match (&bundled, &installed) {
        (Some(runtime), _) => {
            platform::bundled_node_command(runtime, &[runtime.server_cli().to_string_lossy().into_owned(), "--port".to_string(), port])
        }
        (None, Some(cli)) => platform::node_tool_command("node", &[cli.to_string_lossy().into_owned(), "--port".to_string(), port]),
        (None, None) => platform::node_tool_command("npx", &["--yes".to_string(), pixel_agents_package(), "--port".to_string(), port]),
    };
    if bundled.is_none() && installed.is_none() {
        install_server_in_background();
    }
    INHERITED_TERMINAL_VARS.iter().for_each(|name| {
        command.env_remove(name);
    });
    // 從 Finder／檔案總管開啟時沒有這兩個值；內嵌的 xterm.js 支援 256 色與全彩
    let child = command
        .env("TERM", "xterm-256color")
        // 讓終端機裡的 Claude 自動連上工作資料夾相符的 VS Code（跟 VS Code 內建終端機一樣看得到目前開的檔案和選取的行）
        .env("CLAUDE_CODE_AUTO_CONNECT_IDE", "true")
        .env("COLORTERM", "truecolor")
        .current_dir(home_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("無法啟動 pixel-agents（有裝 Node.js 嗎？）：{e}"))?;
    platform::on_spawned(&guard, child.id());

    Ok(OwnedServer {
        child,
        _guard: guard,
    })
}

/// 等 server 開始聽 port；npx 先結束代表啟動失敗
fn wait_until_ready() -> Result<(), String> {
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    while Instant::now() < deadline {
        // 自己開的 server：入口一佔到就連得上，要等的是後面的 Node；沿用別人的就只看入口
        let is_ready = if owns_server() { is_node_up() } else { is_server_up() };
        if is_ready {
            return Ok(());
        }
        let exited = OWNED_SERVER
            .lock()
            .ok()
            .and_then(|mut owned| owned.as_mut().and_then(|s| s.child.try_wait().ok().flatten()));
        if let Some(status) = exited {
            let hint = if runtime::is_bundled() {
                "可以關掉工坊、刪掉資料夾裡的 runtime 資料夾後重開"
            } else {
                "請確認已安裝 Node.js 20 以上"
            };
            return Err(format!("pixel-agents 啟動失敗（{status}）。{hint}"));
        }
        thread::sleep(PROBE_INTERVAL);
    }
    Err(format!("等了 {} 秒 server 還沒起來", STARTUP_TIMEOUT.as_secs()))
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

fn office_url() -> Result<Url, String> {
    office_url_for(&read_token()?)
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

/// Node 後端。3100 已有 server（例如手動跑的 npx、另一個工坊）就直接連，不接管、也不在關閉時停掉它（backend::plan_port）
fn start_and_open(window: WebviewWindow) {
    match backend::plan_port(backend::PortCheck { backend: backend::Backend::Node, port: port(), is_port_served: is_server_up() }) {
        backend::PortPlan::StartOwn => match spawn_server() {
            Ok(owned) => {
                if let Ok(mut slot) = OWNED_SERVER.lock() {
                    *slot = Some(owned);
                }
            }
            Err(e) => return show_error(&window, &e),
        },
        backend::PortPlan::UseExisting => {}
        backend::PortPlan::Refuse(reason) => return show_error(&window, &reason),
    }

    match wait_until_ready().and_then(|_| office_url()) {
        Ok(url) => {
            let _ = window.navigate(url);
        }
        Err(e) => show_error(&window, &e),
    }
}

/// 內建（Rust）後端：在 Tauri 的 async runtime 上啟動，不經 gateway、不開 node。
/// `start` 回來時已經綁好埠，不必像 Node 那樣輪詢等它起來；token 也直接拿 server 的，不讀檔
async fn open_with_embedded_server(window: WebviewWindow) {
    let port = port();
    // 探埠與清登記檔都是阻塞的 I/O（探埠最多 PROBE_TIMEOUT），不放在 async 工作執行緒上
    let checked = tauri::async_runtime::spawn_blocking(move || {
        let plan = backend::plan_port(backend::PortCheck { backend: backend::Backend::Embedded, port, is_port_served: is_server_up() });
        if plan == backend::PortPlan::StartOwn {
            clear_stale_server_records(port);
        }
        plan
    })
    .await;
    let plan = match checked {
        Ok(plan) => plan,
        Err(e) => return show_error(&window, &format!("檢查埠的工作異常結束：{e}")),
    };
    match plan {
        backend::PortPlan::StartOwn => {}
        // 內建後端不會走到 UseExisting（plan_port 只給 Node），保險起見當成拒絕
        backend::PortPlan::UseExisting => return show_error(&window, "內建 server 不沿用別人的 server"),
        backend::PortPlan::Refuse(reason) => return show_error(&window, &reason),
    }
    let request = backend::EmbeddedStart { port, app_dir: platform::app_dir(), home: home_dir() };
    match backend::start(window.app_handle(), request).await.and_then(|token| office_url_for(&token)) {
        Ok(url) => {
            let _ = window.navigate(url);
        }
        Err(e) => show_error(&window, &e),
    }
}

fn owns_server() -> bool {
    OWNED_SERVER.lock().map(|slot| slot.is_some()).unwrap_or(false)
}

// 開 server 的小程式關掉視窗後，多久看一次別的小程式關了沒
const OTHERS_POLL: Duration = Duration::from_secs(2);

fn stop_owned_server() {
    if let Ok(mut slot) = OWNED_SERVER.lock() {
        slot.take();
    }
}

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

/// 再開一個工坊視窗（Ctrl+Shift+N／設定面板）：同一支程式再跑一次，
/// 多開的視窗共用同一個 pixel-agents server，看到的是同一批 agent（見 instances.rs）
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
    // 要在任何執行緒開起來之前改環境變數（見 prepare_env_for_embedded_server）
    if backend::selected() == backend::Backend::Embedded {
        prepare_env_for_embedded_server();
    }
    tauri::Builder::default()
        // 內建 server 開起來後放這裡（Node 後端時一直是空的）
        .manage(backend::EmbeddedServer::default())
        .invoke_handler(tauri::generate_handler![
            set_page_zoom,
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
            pages::page_reveal,
            pages::copy_image_to_clipboard,
            arm_shell_launch,
            pick_folder,
            existing_directories,
            create_project_folder,
            create_chat_folder,
            chats::chat_list,
            chats::chat_move,
            chats::chat_delete,
            file_drop::save_clipboard_image,
            file_drop::clipboard_text,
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
            browser::browser_pick, browser::browser_selection, browser::browser_capture, browser::browser_capture_region, browser::browser_prefer, browser::browser_sessions, downloads::download_reveal, browser::browser_tab_close, browser::browser_popout, browser::browser_popin, browser::browser_window_new_tab, browser::browser_history_panel, browser::browser_reopen_closed, browser_history::browser_history_list, browser_history::browser_history_clear, browser_history::browser_history_remove, browser_history::browser_history_exclude, browser_history::browser_history_include, browser::browser_switch_placement, browser::browser_toggle, browser::browser_dock_rect, browser::browser_dock_cover, browser::browser_placement_state, browser::browser_window_show, browser::browser_window_state, browser::browser_pop_send, browser::browser_pop_owner, browser::browser_pop_chat, browser::browser_pop_annotate, browser::browser_pop_annotating, browser::browser_describe_point, browser::browser_record_start, browser::browser_record_stop, recording::browser_record_status, browser::browser_countdown, claude_sessions::claude_live_sessions, claude_sessions::external_focus, claude_sessions::external_hosts, attention::attention_badge, attention::attention_show_main,
            conversations::delete_conversation,
            git::git_status,
            git::git_repos,
            git::git_diff,
            git::git_log,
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
            files::files_sheet,
            git::git_stage,
            git::git_unstage,
            git::git_commit,
            git::git_pull,
            git::git_push,
            git::git_checkout,
            git::git_discard,
            git::git_restore_discarded,
            git::git_open_in_editor,
            git::git_commit_message,
            git::git_generate_message,
            notify::notify_agent,
            mcp_bridge::sync_agent_names,
            desktop_ops::desktop_confirm_settings,
            desktop_ops::image_preview,
            desktop_ops::set_desktop_confirm_settings,
            desktop_ops::agent_handoff_preview,
            desktop_ops::agent_message_preview,
            desktop_ops::agent_handoff_send,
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
            // 單檔版：MCP server 內嵌在主程式，先解出來，設定面板的「安裝到 Claude Desktop」才找得到
            #[cfg(windows)]
            if let Some(dir) = platform::app_dir() {
                embedded_helpers::extract_mcp_server(&dir);
            }
            // 沒聊過的空對話資料夾放太久就清掉
            std::thread::spawn(chats::cleanup_empty_chats);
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
            let builder =
                WebviewWindowBuilder::new(app, MAIN_WINDOW, WebviewUrl::App("index.html".into()))
                    .title(MAIN_WINDOW_TITLE)
                    .inner_size(1100.0, 760.0)
                    // 預設佔滿桌面（還原時回到上面的大小）
                    .maximized(true)
                    // 主視窗帶著幾乎所有的高權限指令：只能停在 app 自己的頁面，不能被導到別的網址（見 is_app_navigation）
                    .on_navigation(is_app_navigation)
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
                    .initialization_script(include_str!("layout.js"))
                    .initialization_script(include_str!("space-pan.js"))
                    .initialization_script(include_str!("terminal.js"))
                    .initialization_script(include_str!("terminal-weather.js"))
                    .initialization_script(include_str!("weather-live.js"))
                    .initialization_script(include_str!("terminal-bg.js"))
                    .initialization_script(include_str!("terminal-scroll.js"))
                    .initialization_script(include_str!("agent-status.js"))
                    .initialization_script(include_str!("pets.js"))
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
                    .initialization_script(include_str!("page-bridge.js"))
                    .initialization_script(include_str!("page-view.js"))
                    .initialization_script(include_str!("card-badges.js"))
                    .initialization_script(include_str!("dock-drag.js"))
                    .initialization_script(include_str!("share-panel.js"))
                    .initialization_script(include_str!("shell-panel.js"))
                    .initialization_script(include_str!("git-dock.js"))
                    .initialization_script(include_str!("skills-panel.js"))
                    .initialization_script(include_str!("git.js"))
                    .initialization_script(include_str!("page-links.js"))
                    .initialization_script(include_str!("voice-field.js"))
                    .initialization_script(include_str!("voice-input.js"))
                    .initialization_script(include_str!("conversation-delete.js"))
                    .initialization_script(include_str!("external-agents.js"))
                    .initialization_script(include_str!("folder-name.js"))
                    .initialization_script(include_str!("shell-terminal.js"))
                    .initialization_script(include_str!("chat-tools.js"))
                    .initialization_script(include_str!("session-restore.js"))
                    .initialization_script(include_str!("settings-backup.js"))
                    .initialization_script(include_str!("settings-integration.js"))
                    .initialization_script(include_str!("usage-labels.js"))
                    .initialization_script(include_str!("file-drop.js"))
                    .initialization_script(include_str!("notify.js"))
                    .initialization_script(include_str!("card-callout.js"))
                    .initialization_script(include_str!("mcp-bridge.js"))
                    .initialization_script(include_str!("image-gallery.js"))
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
                    .initialization_script(include_str!("phone-push.js"))
                    .initialization_script(include_str!("phone-camera.js"))
                    .initialization_script(include_str!("window-title.js"))
                    .initialization_script(include_str!("command-palette.js"));
            // Windows：Tauri 的拖放攔截只認一般檔案，VS Code 拖出來的會被擋掉；改讓網頁自己收，
            // 檔案總管拖進來的檔案物件再由 file_drop 換回真實路徑。Mac 維持 Tauri 攔截（Finder 拿得到路徑）
            #[cfg(windows)]
            let builder = builder.disable_drag_drop_handler();
            let window = builder.build()?;
            // Windows 沒有選單列（功能都在頁面裡）：把 build_menu 建的空選單從視窗拿掉
            #[cfg(not(target_os = "macos"))]
            let _ = window.remove_menu();
            #[cfg(windows)]
            file_drop::listen_dropped_file_paths(&window);
            let for_close = window.app_handle().clone();
            window.on_window_event(move |event| {
                if let WindowEvent::Destroyed = event {
                    browser::close_with_main(&for_close);
                }
            });
            webview_memory::lower_if_left_in_background(app.handle());
            match backend::selected() {
                backend::Backend::Node => {
                    thread::spawn(move || start_and_open(window));
                }
                backend::Backend::Embedded => {
                    tauri::async_runtime::spawn(open_with_embedded_server(window));
                }
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Tauri 啟動失敗")
        .run(|app, event| {
            // 多開（instances.rs）：server 是這個小程式開的、還有別的小程式在用它，就先不結束（視窗已關、在背景等），
            // 公開網址先關掉；等別的都關了再結束（app.exit 帶 code，不會再進這裡）
            if let RunEvent::ExitRequested { api, code: None, .. } = &event {
                if (owns_server() || backend::is_running(app)) && instances::others_alive() {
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
                // 內建 server：等終端機結束、刪登記檔，最多 backend::SHUTDOWN_LIMIT
                backend::shutdown(app);
                stop_owned_server();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// crates/server 在編譯時讀 .cargo/config.toml 的 PIXEL_AGENTS_VERSION 當畫面上的 pixel-agents 版本，
    /// 要跟 Node 路徑用的版本常數一致（兩個後端切換時右下角的版本不該變）
    #[test]
    fn embedded_server_reports_the_same_pixel_agents_version() {
        assert_eq!(option_env!("PIXEL_AGENTS_VERSION"), Some(PIXEL_AGENTS_VERSION));
    }

    /// Claude 主題跟著小程式主題：淡色→light、Dracula→dark-ansi（吃終端機的 16 色），其他深色不指定
    #[test]
    fn claude_theme_follows_app_theme() {
        assert_eq!(claude_theme_of("latte"), Some("light"));
        assert_eq!(claude_theme_of("dracula"), Some("dark-ansi"));
        assert_eq!(claude_theme_of("purple"), None);
    }

    /// agent 終端機裡的 hook 與 `node ...am.mjs` 靠 PATH 找 node：內附 node 的資料夾要在最前面，蓋過使用者自己的 Node
    #[cfg(windows)]
    #[test]
    fn bundled_node_dir_comes_first_in_the_path_of_the_server() {
        let runtime_dir = std::path::PathBuf::from(r"C:\\pa-test\\runtime\\id");
        let command = platform::bundled_node_command(&runtime::Runtime::at(runtime_dir.clone()), &["x.js".to_string()]);
        assert_eq!(command.get_program(), runtime_dir.join("node.exe").as_os_str());
        let path = command
            .get_envs()
            .find(|(name, _)| *name == "PATH")
            .and_then(|(_, value)| value)
            .expect("PATH 要被設定");
        let dirs: Vec<_> = std::env::split_paths(path).collect();
        // claude shim 資料夾（有的話）排在最前面，內附 node 緊接在後
        assert!(dirs.iter().take(2).any(|dir| dir == &runtime_dir), "內附 node 要在 PATH 最前面：{dirs:?}");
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
        ["http://tauri.localhost/index.html", "https://tauri.localhost/", "tauri://localhost/index.html", "http://127.0.0.1:3100/?token=x", "about:blank"]
            .iter()
            .for_each(|url| assert!(is_app_navigation(&url.parse().unwrap()), "{url} should be allowed"));
        ["http://127.0.0.1:5173/", "http://127.0.0.1/", "http://localhost:3100/", "https://example.com/", "file:///C:/Windows/win.ini", "https://evil.example/tauri.localhost"]
            .iter()
            .for_each(|url| assert!(!is_app_navigation(&url.parse().unwrap()), "{url} should be blocked"));
    }
}
