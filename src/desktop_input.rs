//! 桌面操作（MCP 的 desktop_input 走瀏覽器控制埠來這裡，見 desktop_ops.rs）：
//! 把視窗帶到前景、點擊（座標或畫面上的文字）、打字、貼上、按鍵、捲動、拖曳、視窗管理、等一下。
//! 一次可以交一批步驟，MCP 那邊會先在工坊跳 toast 列出整批步驟，倒數內沒被拒絕才送來執行；
//! dry_run 只回「會做什麼」的說明（含點擊位置現在是哪個視窗），給 toast 用，不動任何東西。
//! 執行期間有安全機制（desktop_guard.rs）：Esc 兩下中止、使用者動了滑鼠就中止、同時只准一批。
//! 做完會自動附一張結果截圖與畫面變化比例，agent 不用再多呼叫一次 desktop_screenshot。
//! 純計算（解析步驟、說明文字、判斷）跟碰系統的部分（`sys`，用 SendInput）分開，前者有單元測試。

use serde_json::{json, Value};

use crate::browser_devtools::{parse_key, KeyPress, MODIFIER_ALT, MODIFIER_CTRL, MODIFIER_META, MODIFIER_SHIFT};
use crate::desktop_capture::{self, to_screen};
use crate::desktop_guard::{self, Guard};
use crate::{desktop_ocr, desktop_read, desktop_uia, desktop_watch};

const MAX_STEPS: usize = 30;
const MAX_TYPED_CHARS: usize = 2000;
const MAX_PASTED_CHARS: usize = 20_000;
const MAX_WAIT_MS: u64 = 10_000;
const MAX_SCROLL_NOTCHES: i32 = 50;
// 步驟之間讓程式反應的時間
const STEP_GAP_MS: u64 = 120;
// 整批做完後等畫面穩定再截結果圖
const AFTER_SETTLE_MS: u64 = 400;
// 貼上後等程式讀完剪貼簿再還原
const PASTE_SETTLE_MS: u64 = 250;
// 打字每次送這麼多字就檢查一次有沒有被叫停
const TYPE_CHUNK_CHARS: usize = 40;
// wait 拆成這麼長的小段，每段之間檢查有沒有被叫停
const WAIT_SLICE_MS: u64 = 100;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum WindowOp {
    Maximize,
    Minimize,
    Restore,
    Close,
    Move { left: i32, top: i32 },
    Resize { width: i32, height: i32 },
}

#[derive(Debug, PartialEq)]
pub(crate) enum Step {
    Focus { window: Option<i64>, title: Option<String> },
    Click { x: f64, y: f64, button: Button, is_double: bool, expect_name: Option<String> },
    ClickText { text: String, button: Button, is_double: bool, language: Option<String> },
    Type { text: String },
    Paste { text: String },
    Key { description: String },
    Wait { ms: u64 },
    /// notches：正數往下、負數往上，一格約三行；at 沒給就在游標現在的位置捲
    Scroll { at: Option<(f64, f64)>, notches: i32 },
    Drag { from: (f64, f64), to: (f64, f64) },
    Window { op: WindowOp, window: Option<i64>, title: Option<String> },
}

impl Step {
    /// 這個步驟的座標要照截圖換算：沒有截圖就沒辦法做
    fn needs_shot(&self) -> bool {
        matches!(self, Step::Click { .. } | Step::Drag { .. } | Step::Scroll { at: Some(_), .. })
    }
}

fn parse_button(name: &str) -> Result<Button, String> {
    match name {
        "left" => Ok(Button::Left),
        "right" => Ok(Button::Right),
        "middle" => Ok(Button::Middle),
        other => Err(format!("button 只能是 left、right、middle，不是「{other}」")),
    }
}

fn text_field(step: &Value, key: &str) -> Option<String> {
    step.get(key).and_then(Value::as_str).filter(|text| !text.trim().is_empty()).map(str::to_owned)
}

fn int_field(step: &Value, key: &str) -> Result<i32, String> {
    step.get(key).and_then(Value::as_i64).and_then(|value| i32::try_from(value).ok()).ok_or_else(|| format!("缺少 {key}（整數）"))
}

fn parse_window_op(step: &Value) -> Result<WindowOp, String> {
    let op = step.get("op").and_then(Value::as_str).ok_or("window 要給 op（maximize、minimize、restore、close、move、resize）")?;
    match op {
        "maximize" => Ok(WindowOp::Maximize),
        "minimize" => Ok(WindowOp::Minimize),
        "restore" => Ok(WindowOp::Restore),
        "close" => Ok(WindowOp::Close),
        "move" => Ok(WindowOp::Move { left: int_field(step, "left")?, top: int_field(step, "top")? }),
        "resize" => {
            let (width, height) = (int_field(step, "width")?, int_field(step, "height")?);
            if width < 1 || height < 1 {
                return Err("resize 的 width、height 要大於 0".to_string());
            }
            Ok(WindowOp::Resize { width, height })
        }
        other => Err(format!("不認得的 op「{other}」（可用 maximize、minimize、restore、close、move、resize）")),
    }
}

fn parse_step(step: &Value) -> Result<Step, String> {
    let action = step.get("action").and_then(Value::as_str).ok_or("每個步驟都要有 action（focus、click、click_text、type、paste、key、wait、scroll、drag、window）")?;
    let button = || parse_button(step.get("button").and_then(Value::as_str).unwrap_or("left"));
    let is_double = step.get("double").and_then(Value::as_bool).unwrap_or(false);
    let number = |key: &str| step.get(key).and_then(Value::as_f64);
    match action {
        "focus" => {
            let (window, title) = (step.get("window").and_then(Value::as_i64), text_field(step, "title"));
            if window.is_none() && title.is_none() {
                return Err("focus 要給 window（編號）或 title（標題片段）".to_string());
            }
            Ok(Step::Focus { window, title })
        }
        "click" => match (number("x"), number("y")) {
            (Some(x), Some(y)) => Ok(Step::Click { x, y, button: button()?, is_double, expect_name: text_field(step, "expect_name") }),
            _ => Err("click 要給 x 與 y（截圖上看到的像素座標）；要用畫面上的文字找按鈕請用 click_text".to_string()),
        },
        "click_text" => {
            let text = text_field(step, "text").ok_or("click_text 要給 text（畫面上要點的那段文字）")?;
            Ok(Step::ClickText { text, button: button()?, is_double, language: text_field(step, "ocr_language") })
        }
        "type" => {
            let text = step.get("text").and_then(Value::as_str).filter(|text| !text.is_empty()).ok_or("type 要給 text")?;
            if text.chars().count() > MAX_TYPED_CHARS {
                return Err(format!("一次最多打 {MAX_TYPED_CHARS} 字（長文字請用 paste）"));
            }
            Ok(Step::Type { text: text.to_owned() })
        }
        "paste" => {
            let text = step.get("text").and_then(Value::as_str).filter(|text| !text.is_empty()).ok_or("paste 要給 text")?;
            if text.chars().count() > MAX_PASTED_CHARS {
                return Err(format!("一次最多貼 {MAX_PASTED_CHARS} 字"));
            }
            Ok(Step::Paste { text: text.to_owned() })
        }
        "key" => {
            let description = step.get("key").and_then(Value::as_str).ok_or("key 要給按鍵，例如 Enter、Control+C、Alt+F4")?;
            parse_key(description)?;
            Ok(Step::Key { description: description.to_owned() })
        }
        "wait" => {
            let ms = step.get("ms").and_then(Value::as_u64).ok_or("wait 要給 ms（毫秒）")?;
            if ms > MAX_WAIT_MS {
                return Err(format!("wait 最多 {MAX_WAIT_MS} 毫秒"));
            }
            Ok(Step::Wait { ms })
        }
        "scroll" => {
            let notches = int_field(step, "dy").map_err(|_| "scroll 要給 dy（捲幾格，正數往下、負數往上）".to_string())?;
            if notches == 0 || notches.abs() > MAX_SCROLL_NOTCHES {
                return Err(format!("dy 要在 1 到 {MAX_SCROLL_NOTCHES} 格之間（負數往上）"));
            }
            let at = match (number("x"), number("y")) {
                (Some(x), Some(y)) => Some((x, y)),
                (None, None) => None,
                _ => return Err("scroll 的 x、y 要一起給，或都不給（在游標現在的位置捲）".to_string()),
            };
            Ok(Step::Scroll { at, notches })
        }
        "drag" => match (number("x"), number("y"), number("to_x"), number("to_y")) {
            (Some(x), Some(y), Some(to_x), Some(to_y)) => Ok(Step::Drag { from: (x, y), to: (to_x, to_y) }),
            _ => Err("drag 要給 x、y（起點）與 to_x、to_y（終點），都是截圖上看到的像素座標".to_string()),
        },
        "window" => {
            let (window, title) = (step.get("window").and_then(Value::as_i64), text_field(step, "title"));
            Ok(Step::Window { op: parse_window_op(step)?, window, title })
        }
        other => Err(format!("不認得的 action「{other}」（可用 focus、click、click_text、type、paste、key、wait、scroll、drag、window）")),
    }
}

pub(crate) fn parse_steps(args: &Value) -> Result<Vec<Step>, String> {
    let steps = args.get("steps").and_then(Value::as_array).ok_or("缺少 steps（步驟清單）")?;
    if steps.is_empty() || steps.len() > MAX_STEPS {
        return Err(format!("steps 要有 1 到 {MAX_STEPS} 個步驟"));
    }
    steps.iter().enumerate().map(|(index, step)| parse_step(step).map_err(|e| format!("第 {} 步：{e}", index + 1))).collect()
}

fn button_text(button: Button) -> &'static str {
    match button {
        Button::Left => "左鍵",
        Button::Right => "右鍵",
        Button::Middle => "中鍵",
    }
}

fn window_ref_text(window: Option<i64>, title: &Option<String>) -> String {
    match (window, title) {
        (_, Some(title)) => format!("「{title}」"),
        (Some(handle), None) => format!("編號 {handle}"),
        (None, None) => "目前操作的視窗".to_string(),
    }
}

fn window_op_text(op: &WindowOp) -> String {
    match op {
        WindowOp::Maximize => "最大化".to_string(),
        WindowOp::Minimize => "最小化".to_string(),
        WindowOp::Restore => "還原".to_string(),
        WindowOp::Close => "關閉（可能丟掉沒存檔的資料）".to_string(),
        WindowOp::Move { left, top } => format!("移到螢幕 ({left}, {top})"),
        WindowOp::Resize { width, height } => format!("調整大小成 {width}×{height}"),
    }
}

/// 一個步驟的說明文字（純計算）；點擊類的 under 是那個位置現在是哪個視窗
fn describe_step(step: &Step, under: Option<&str>) -> String {
    let place = || under.map(|title| format!("，現在那裡是「{title}」")).unwrap_or_default();
    match step {
        Step::Focus { window, title } => format!("把視窗帶到前景：{}", title.clone().unwrap_or_else(|| format!("編號 {}", window.unwrap_or_default()))),
        Step::Click { x, y, button, is_double, expect_name } => {
            let expect = expect_name.as_ref().map(|name| format!("，那裡的元件名稱要含「{name}」才點")).unwrap_or_default();
            format!("{}{}點一下 截圖上的 ({}, {}){}{expect}", button_text(*button), if *is_double { "連" } else { "" }, x.round(), y.round(), place())
        }
        Step::ClickText { text, button, is_double, .. } => format!("{}{}點一下 畫面上的文字「{text}」（用 OCR 找，找不到或有好幾處就不點）", button_text(*button), if *is_double { "連" } else { "" }),
        Step::Type { text } => format!("打字：{text}"),
        Step::Paste { text } => format!("貼上文字（{} 字，貼完會還原你的剪貼簿）：{}", text.chars().count(), text.chars().take(200).collect::<String>()),
        Step::Key { description } => format!("按鍵：{description}"),
        Step::Wait { ms } => format!("等 {ms} 毫秒"),
        Step::Scroll { at, notches } => {
            let direction = if *notches > 0 { "往下" } else { "往上" };
            let at_text = at.map(|(x, y)| format!("在截圖上的 ({}, {}){}", x.round(), y.round(), place())).unwrap_or_else(|| "在游標現在的位置".to_string());
            format!("滑鼠滾輪{direction}捲 {} 格（{at_text}）", notches.abs())
        }
        Step::Drag { from, to } => format!("按住左鍵從截圖上的 ({}, {}){} 拖到 ({}, {})", from.0.round(), from.1.round(), place(), to.0.round(), to.1.round()),
        Step::Window { op, window, title } => format!("視窗{}：{}", window_op_text(op), window_ref_text(*window, title)),
    }
}

/// 點擊類步驟的（截圖座標）起點；說明時用來查那個位置現在是哪個視窗
fn click_point(step: &Step) -> Option<(f64, f64)> {
    match step {
        Step::Click { x, y, .. } => Some((*x, *y)),
        Step::Drag { from, .. } => Some(*from),
        Step::Scroll { at, .. } => *at,
        _ => None,
    }
}

/// 要執行的步驟轉成螢幕座標後的說明（給 toast）。不動任何東西
fn describe(steps: &[Step]) -> Result<String, String> {
    let shot = desktop_capture::last_shot();
    let lines = steps
        .iter()
        .enumerate()
        .map(|(index, step)| {
            let under = match (click_point(step), &shot) {
                (Some((x, y)), Some(shot)) => desktop_capture::current_origin(shot).ok().and_then(|origin| sys::window_at(to_screen((x, y), origin, shot.scale))).map(|(_, title)| title).filter(|title| !title.is_empty()),
                _ => None,
            };
            format!("{}. {}", index + 1, describe_step(step, under.as_deref()))
        })
        .collect::<Vec<_>>();
    Ok(lines.join("\n"))
}

/// 一批操作進行到哪了：點擊要落在哪個視窗、游標最後被 agent 放在哪（用來發現使用者自己動了滑鼠）
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Context {
    target: Option<i64>,
    cursor: Option<(i32, i32)>,
}

/// desktop_input：dry_run 只回說明；否則照順序執行，做完附結果截圖
pub fn run(args: &Value) -> Result<String, String> {
    let steps = parse_steps(args)?;
    if args.get("dry_run").and_then(Value::as_bool).unwrap_or(false) {
        return describe(&steps);
    }
    let report = parse_report(args)?;
    let shot = desktop_capture::last_shot();
    if steps.iter().any(Step::needs_shot) && shot.is_none() {
        return Err("要點擊、拖曳前先用 desktop_screenshot 截一張圖，座標是照那張圖算的".to_string());
    }
    let guard = Guard::exclusive()?;
    // 點擊要落在哪個視窗：一開始是截圖的那個視窗，focus 之後換成帶到前景的那個
    let first_target = shot.as_ref().and_then(|shot| shot.window_handle);
    let before = Snapshot::take(first_target);
    let last = steps.iter().enumerate().try_fold(Context { target: first_target, cursor: None }, |context, (index, step)| {
        let next = execute(step, Run { shot: shot.as_ref(), context, guard: &guard }).map_err(|e| format!("第 {} 步（{}）失敗：{e}。前面的步驟已經做了", index + 1, describe_step(step, None)))?;
        std::thread::sleep(std::time::Duration::from_millis(STEP_GAP_MS));
        Ok::<Context, String>(next)
    })?;
    std::thread::sleep(std::time::Duration::from_millis(AFTER_SETTLE_MS));
    Ok(format!("已照順序做完 {} 個步驟。{}", steps.len(), result_report(&before, last.target, report)))
}

/// 操作前的畫面（比對有沒有變化、事後稽核用）；抓不到就是沒有，不影響操作
struct Snapshot {
    target: Option<i64>,
    thumbnail: Option<Vec<u8>>,
    saved_path: Option<String>,
}

impl Snapshot {
    fn take(target: Option<i64>) -> Snapshot {
        let frame = capture_target(target).ok().map(|(_, frame)| frame);
        Snapshot {
            target,
            thumbnail: frame.as_ref().map(desktop_watch::thumbnail),
            saved_path: frame.as_ref().and_then(|frame| desktop_capture::save_frame(frame).ok()).map(|path| path.to_string_lossy().into_owned()),
        }
    }
}

/// 視窗（編號）或整個桌面（None）現在的畫面
fn capture_target(target: Option<i64>) -> Result<(Option<desktop_capture::WindowInfo>, desktop_capture::Frame), String> {
    let info = match target {
        Some(handle) => desktop_capture::resolve_target(&json!({ "window": handle }))?,
        None => None,
    };
    let frame = desktop_capture::capture_frame(&info)?;
    Ok((info, frame))
}

/// 畫面變化的說明（純計算）：完全沒變多半是操作沒生效，要明講但不自動重試（危險按鈕重點會出事）
fn change_note(percent: Option<f64>) -> String {
    match percent {
        Some(percent) if percent < f64::EPSILON => "畫面幾乎沒有變化（小於偵測門檻），這批操作可能沒有生效，請看下面的截圖確認（工具不會自動重試）。".to_string(),
        Some(percent) => format!("畫面變化約 {percent:.1}%。"),
        None => String::new(),
    }
}

/// 做完後要附什麼（agent 讀圖一張要幾千 token，預設只附文字）：
/// silent 只有畫面變化；text（預設）附視窗裡的元件或文字與座標；image 附結果截圖（真的要看畫面才用）
#[derive(Clone, Copy, Debug, PartialEq)]
enum Report {
    Silent,
    Text,
    Image,
}

fn parse_report(args: &Value) -> Result<Report, String> {
    match args.get("report").and_then(Value::as_str) {
        None | Some("text") => Ok(Report::Text),
        Some("none") => Ok(Report::Silent),
        Some("image") => Ok(Report::Image),
        Some(other) => Err(format!("report 只能是 none、text、image，不是「{other}」")),
    }
}

/// text 模式最多列幾行
const TEXT_REPORT_LINES: usize = 40;

/// 做完後的結果：畫面變化，依 report 附文字或新截圖（之後的座標以它為準），再加操作前後的存證截圖路徑
fn result_report(before: &Snapshot, final_target: Option<i64>, report: Report) -> String {
    let before_line = before.saved_path.as_ref().map(|path| format!("\n操作前截圖：{path}")).unwrap_or_default();
    let (info, frame) = match capture_target(final_target) {
        Ok(captured) => captured,
        Err(reason) => return format!("沒有附結果（{reason}）。要看結果請自己 desktop_read 或 desktop_screenshot。{before_line}"),
    };
    let percent = (before.target == final_target).then(|| before.thumbnail.as_ref().map(|thumb| desktop_watch::changed_percent(thumb, &desktop_watch::thumbnail(&frame)))).flatten();
    let change = change_note(percent);
    let is_unchanged = percent.is_some_and(|percent| percent < f64::EPSILON);
    // 整個桌面沒辦法用文字列（元件太多），text 模式退回給圖
    let wants_image = report == Report::Image || (report == Report::Text && info.is_none());
    if wants_image {
        return match desktop_capture::save_shot(&frame, &info) {
            Ok(text) => format!("{change}{text}\n之後 desktop_input 的座標以這張新截圖為準。{before_line}"),
            Err(reason) => format!("{change}沒有附結果截圖（{reason}）。{before_line}"),
        };
    }
    let after_line = desktop_capture::save_frame(&frame).ok().map(|path| format!("\n操作後截圖：{}", path.to_string_lossy())).unwrap_or_default();
    let audit = format!("{before_line}{after_line}\n（前後截圖只供事後稽核，不必讀）");
    // 畫面沒變就不附文字：內容跟上次一樣，列出來只是浪費 token
    let body = match (&info, report, is_unchanged) {
        (Some(window), Report::Text, false) => {
            desktop_capture::remember_native_shot(&frame, &info);
            format!("\n{}\n之後 desktop_input 的座標以上面的為準。", desktop_read::summary(window, &frame, None, TEXT_REPORT_LINES))
        }
        _ => String::new(),
    };
    format!("{change}{body}{audit}")
}

/// 點擊前確認座標底下就是預期的視窗（純計算）。沒有預期視窗（整個桌面的截圖、沒 focus）就不擋。
/// 工坊或別的視窗被帶到最上層蓋住目標時，座標點下去會點到錯的地方，所以不符就停下回報
fn check_click_target(expected: Option<i64>, hit: Option<(i64, String)>) -> Result<(), String> {
    let Some(expected) = expected else { return Ok(()) };
    match hit {
        Some((handle, _)) if handle == expected => Ok(()),
        Some((_, title)) => Err(format!("那個座標現在是「{title}」，不是要操作的視窗（編號 {expected}）；可能被別的視窗蓋住了，所以沒有操作。請重新 desktop_screenshot 確認畫面")),
        None => Err(format!("那個座標底下找不到視窗，不是要操作的視窗（編號 {expected}），所以沒有操作")),
    }
}

/// 使用者自己動了滑鼠就中止（位移的判斷在 desktop_guard）
fn check_user_cursor(expected: Option<(i32, i32)>) -> Result<(), String> {
    let Some(expected) = expected else { return Ok(()) };
    let actual = sys::cursor_pos()?;
    if desktop_guard::has_user_moved(expected, actual) {
        return Err(format!("偵測到你自己動了滑鼠（游標在 ({}, {})，不是 agent 放的 ({}, {})），為了不搶你的滑鼠已經中止", actual.0, actual.1, expected.0, expected.1));
    }
    Ok(())
}

/// 找要操作的視窗編號：window 直接用，title 要剛好符合一個；都沒給就用 fallback
fn resolve_window(window: Option<i64>, title: &Option<String>, fallback: Option<i64>) -> Result<i64, String> {
    let windows = desktop_capture::sys::list_windows()?;
    match (window, title) {
        (Some(handle), _) => windows.iter().find(|candidate| candidate.handle == handle).map(|candidate| candidate.handle).ok_or_else(|| format!("找不到編號 {handle} 的視窗（先用 desktop_windows 列出來）")),
        (None, Some(title)) => desktop_capture::pick_by_title(&windows, title).map(|candidate| candidate.handle),
        (None, None) => fallback.ok_or_else(|| "沒指定視窗，也還沒有目前操作的視窗（先 focus 或先截圖一個視窗）".to_string()),
    }
}

/// 一個步驟執行時需要的環境
struct Run<'a> {
    shot: Option<&'a desktop_capture::Shot>,
    context: Context,
    guard: &'a Guard,
}

/// 截圖上的點換成螢幕座標
fn screen_point(shot: Option<&desktop_capture::Shot>, point: (f64, f64)) -> Result<(i32, i32), String> {
    let shot = shot.ok_or("沒有截圖可以換算座標")?;
    Ok(to_screen(point, desktop_capture::current_origin(shot)?, shot.scale))
}

/// 點擊前的檢查：座標底下是預期的視窗
fn verify_point(context: Context, point: (i32, i32)) -> Result<(), String> {
    check_click_target(context.target, sys::window_at(point))
}

/// 用 OCR 在目前的目標畫面找文字，回傳要點的螢幕座標；找不到或有好幾處都不點
fn click_with_text(text: &str, language: Option<&str>, target: Option<i64>) -> Result<(i32, i32), String> {
    let (_, frame) = capture_target(target)?;
    let lines = desktop_ocr::recognize(&frame, language)?;
    match desktop_ocr::locate(&lines, text).as_slice() {
        [] => Err(format!("畫面上找不到文字「{text}」。{}", desktop_ocr::read_note(&desktop_ocr::text_of(&lines), 300))),
        [only] => {
            let (x, y) = only.center();
            Ok((frame.origin.0 + x.round() as i32, frame.origin.1 + y.round() as i32))
        }
        several => Err(format!("畫面上有 {} 處都是「{text}」，不知道要點哪個；請改用 click 與座標（可加 expect_name 確認）", several.len())),
    }
}

/// 執行一個步驟，回傳之後的環境（focus 會換成帶到前景的視窗；點擊類會記下游標放在哪）
fn execute(step: &Step, Run { shot, context, guard }: Run) -> Result<Context, String> {
    guard.check()?;
    check_user_cursor(context.cursor)?;
    match step {
        Step::Focus { window, title } => {
            let handle = resolve_window(*window, title, None).map_err(|e| format!("找不到要帶到前景的視窗：{e}"))?;
            sys::bring_to_front(handle)?;
            Ok(Context { target: Some(handle), ..context })
        }
        Step::Click { x, y, button, is_double, expect_name } => {
            let point = screen_point(shot, (*x, *y))?;
            verify_point(context, point)?;
            if let Some(expected) = expect_name {
                desktop_uia::check_expected_name(expected, point)?;
            }
            sys::click(sys::Click { x: point.0, y: point.1, button: *button, is_double: *is_double })?;
            Ok(Context { cursor: Some(point), ..context })
        }
        Step::ClickText { text, button, is_double, language } => {
            let point = click_with_text(text, language.as_deref(), context.target)?;
            verify_point(context, point)?;
            sys::click(sys::Click { x: point.0, y: point.1, button: *button, is_double: *is_double })?;
            Ok(Context { cursor: Some(point), ..context })
        }
        Step::Type { text } => {
            // 長文字分段打，每段之間檢查有沒有被叫停（逐字打 2000 字要十幾秒）
            let chars: Vec<char> = text.chars().collect();
            chars.chunks(TYPE_CHUNK_CHARS).try_for_each(|chunk| {
                guard.check()?;
                sys::type_text(&chunk.iter().collect::<String>())
            })?;
            Ok(context)
        }
        Step::Paste { text } => paste_text(text).map(|()| context),
        Step::Key { description } => {
            desktop_guard::mark_self_input();
            sys::press_key(&parse_key(description)?).map(|()| context)
        }
        Step::Wait { ms } => {
            let slices = (*ms).div_ceil(WAIT_SLICE_MS);
            (0..slices).try_for_each(|slice| {
                guard.check()?;
                let slice_ms = WAIT_SLICE_MS.min(*ms - slice * WAIT_SLICE_MS);
                std::thread::sleep(std::time::Duration::from_millis(slice_ms));
                Ok::<(), String>(())
            })?;
            Ok(context)
        }
        Step::Scroll { at, notches } => {
            let cursor = match at {
                Some(point) => {
                    let point = screen_point(shot, *point)?;
                    verify_point(context, point)?;
                    sys::move_cursor(point)?;
                    point
                }
                None => {
                    let here = sys::cursor_pos()?;
                    verify_point(context, here)?;
                    here
                }
            };
            sys::scroll(*notches)?;
            Ok(Context { cursor: Some(cursor), ..context })
        }
        Step::Drag { from, to } => {
            let (start, end) = (screen_point(shot, *from)?, screen_point(shot, *to)?);
            verify_point(context, start)?;
            verify_point(context, end)?;
            sys::drag(start, end)?;
            Ok(Context { cursor: Some(end), ..context })
        }
        Step::Window { op, window, title } => {
            let handle = resolve_window(*window, title, context.target)?;
            sys::window_op(handle, op)?;
            Ok(context)
        }
    }
}

/// 剪貼簿原本的內容：貼完要還原，免得蓋掉使用者複製的東西
enum SavedClipboard {
    Text(String),
    Image(arboard::ImageData<'static>),
    Empty,
}

fn paste_text(text: &str) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| format!("開不了剪貼簿：{e}"))?;
    let saved = clipboard.get_text().map(SavedClipboard::Text).or_else(|_| clipboard.get_image().map(SavedClipboard::Image)).unwrap_or(SavedClipboard::Empty);
    clipboard.set_text(text.to_owned()).map_err(|e| format!("寫不進剪貼簿：{e}"))?;
    desktop_guard::mark_self_input();
    let pasted = sys::press_key(&parse_key("Control+V")?);
    std::thread::sleep(std::time::Duration::from_millis(PASTE_SETTLE_MS));
    let restored = match saved {
        SavedClipboard::Text(original) => clipboard.set_text(original),
        SavedClipboard::Image(original) => clipboard.set_image(original),
        SavedClipboard::Empty => clipboard.clear(),
    };
    pasted?;
    restored.map_err(|e| format!("已貼上，但剪貼簿沒能還原：{e}"))
}

/// 修飾鍵位元對應的 Windows 虛擬鍵碼（純計算）
fn modifier_keys(modifiers: u32) -> Vec<u16> {
    [(MODIFIER_CTRL, 0x11u16), (MODIFIER_ALT, 0x12), (MODIFIER_SHIFT, 0x10), (MODIFIER_META, 0x5B)]
        .iter()
        .filter(|(bit, _)| modifiers & bit != 0)
        .map(|(_, key)| *key)
        .collect()
}

#[cfg(windows)]
mod sys {
    use super::{modifier_keys, Button, KeyPress, WindowOp};
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
        MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT, MOUSE_EVENT_FLAGS, VIRTUAL_KEY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetCursorPos, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic, PostMessageW, SetCursorPos, SetForegroundWindow, SetWindowPos, ShowWindow,
        WindowFromPoint, GA_ROOT, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, WM_CLOSE,
    };

    // 按下與放開之間、點兩下之間的間隔：太快有些程式會漏掉
    const CLICK_GAP_MS: u64 = 40;
    const DOUBLE_CLICK_GAP_MS: u64 = 80;
    const KEY_GAP_MS: u64 = 8;
    const VK_MENU: u16 = 0x12;
    // 帶到前景後等到它真的是前景視窗才往下做：還沒切好就點，第一下常被拿去啟動視窗而沒作用；最多等這麼久
    const FOREGROUND_SETTLE_MS: u64 = 150;
    const FOREGROUND_WAIT_MS: u64 = 1500;
    const FOREGROUND_POLL_MS: u64 = 50;
    // 滑鼠滾輪一格的刻度（Windows 的 WHEEL_DELTA）
    const WHEEL_DELTA: i32 = 120;
    // 拖曳分幾段慢慢移過去：有些程式要看到中間的移動才認得是拖曳
    const DRAG_STEPS: i32 = 12;
    const DRAG_STEP_MS: u64 = 15;

    pub struct Click {
        pub x: i32,
        pub y: i32,
        pub button: Button,
        pub is_double: bool,
    }

    fn send(inputs: &[INPUT]) -> Result<(), String> {
        // SAFETY：inputs 是這個函式呼叫期間有效的陣列，大小用 INPUT 的實際大小
        let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
        if sent as usize == inputs.len() {
            Ok(())
        } else {
            Err("系統沒有接受輸入（對方可能是以系統管理員身分執行的程式，工坊也要用系統管理員開才送得進去）".to_string())
        }
    }

    fn key_input(virtual_key: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(virtual_key), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
    }

    fn mouse_input(flags: MOUSE_EVENT_FLAGS, data: u32) -> INPUT {
        INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: data, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
    }

    pub fn cursor_pos() -> Result<(i32, i32), String> {
        let mut point = POINT::default();
        // SAFETY：point 是這個函式裡的區域變數，只讀游標位置
        unsafe { GetCursorPos(&mut point) }.map_err(|e| format!("讀不到游標位置：{e}"))?;
        Ok((point.x, point.y))
    }

    pub fn move_cursor((x, y): (i32, i32)) -> Result<(), String> {
        // SAFETY：只是移動游標
        unsafe { SetCursorPos(x, y) }.map_err(|e| format!("移不動游標：{e}"))?;
        std::thread::sleep(std::time::Duration::from_millis(CLICK_GAP_MS));
        Ok(())
    }

    pub fn click(Click { x, y, button, is_double }: Click) -> Result<(), String> {
        move_cursor((x, y))?;
        let (down, up) = match button {
            Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            Button::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        };
        (0..if is_double { 2 } else { 1 }).try_for_each(|round| {
            if round > 0 {
                std::thread::sleep(std::time::Duration::from_millis(DOUBLE_CLICK_GAP_MS));
            }
            send(&[mouse_input(down, 0)])?;
            std::thread::sleep(std::time::Duration::from_millis(CLICK_GAP_MS));
            send(&[mouse_input(up, 0)])
        })
    }

    /// 滑鼠滾輪：notches 正數往下、負數往上（Windows 的滾輪方向相反，往下是負的）
    pub fn scroll(notches: i32) -> Result<(), String> {
        send(&[mouse_input(MOUSEEVENTF_WHEEL, (-notches * WHEEL_DELTA) as u32)])
    }

    /// 按住左鍵從 from 慢慢拖到 to 再放開；中途失敗也一定放開，免得左鍵卡在按下
    pub fn drag(from: (i32, i32), to: (i32, i32)) -> Result<(), String> {
        move_cursor(from)?;
        send(&[mouse_input(MOUSEEVENTF_LEFTDOWN, 0)])?;
        let moved = (1..=DRAG_STEPS).try_for_each(|step| {
            let point = (from.0 + (to.0 - from.0) * step / DRAG_STEPS, from.1 + (to.1 - from.1) * step / DRAG_STEPS);
            // SAFETY：只是移動游標
            unsafe { SetCursorPos(point.0, point.1) }.map_err(|e| format!("移不動游標：{e}"))?;
            std::thread::sleep(std::time::Duration::from_millis(DRAG_STEP_MS));
            Ok::<(), String>(())
        });
        std::thread::sleep(std::time::Duration::from_millis(CLICK_GAP_MS));
        let released = send(&[mouse_input(MOUSEEVENTF_LEFTUP, 0)]);
        moved.and(released)
    }

    /// 用 Unicode 輸入法打字：中文、符號都可以，不受鍵盤配置影響
    pub fn type_text(text: &str) -> Result<(), String> {
        text.encode_utf16().try_for_each(|unit| {
            send(&[key_input(0, unit, KEYEVENTF_UNICODE), key_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)])?;
            std::thread::sleep(std::time::Duration::from_millis(KEY_GAP_MS));
            Ok(())
        })
    }

    pub fn press_key(press: &KeyPress) -> Result<(), String> {
        let modifiers = modifier_keys(press.modifiers);
        let main = if press.virtual_key == 0 {
            // 沒有虛擬鍵碼的符號（例如 @）：用 Unicode 打
            return press.text.as_deref().map_or(Err("這個按鍵沒辦法送出".to_string()), type_text);
        } else {
            press.virtual_key as u16
        };
        let down: Vec<INPUT> = modifiers.iter().map(|key| key_input(*key, 0, KEYBD_EVENT_FLAGS(0))).chain([key_input(main, 0, KEYBD_EVENT_FLAGS(0))]).collect();
        let up: Vec<INPUT> = [key_input(main, 0, KEYEVENTF_KEYUP)].into_iter().chain(modifiers.iter().rev().map(|key| key_input(*key, 0, KEYEVENTF_KEYUP))).collect();
        send(&down)?;
        std::thread::sleep(std::time::Duration::from_millis(KEY_GAP_MS));
        send(&up)
    }

    /// 把視窗帶到前景（最小化的先還原）。Windows 不讓背景程式隨便搶前景，先送一次 Alt 按鍵讓系統當成使用者操作
    pub fn bring_to_front(handle: i64) -> Result<(), String> {
        let hwnd = HWND(handle as *mut std::ffi::c_void);
        // SAFETY：hwnd 是剛列出來的視窗；失敗只是沒切成功
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            send(&[key_input(VK_MENU, 0, KEYBD_EVENT_FLAGS(0)), key_input(VK_MENU, 0, KEYEVENTF_KEYUP)])?;
            let is_front = SetForegroundWindow(hwnd).as_bool();
            std::thread::sleep(std::time::Duration::from_millis(FOREGROUND_SETTLE_MS));
            if !is_front {
                return Err("Windows 不讓切到那個視窗（可能是系統管理員權限的程式）".to_string());
            }
            let polls = FOREGROUND_WAIT_MS / FOREGROUND_POLL_MS;
            let is_settled = (0..polls).any(|_| {
                let is_now_front = GetForegroundWindow() == hwnd;
                if !is_now_front {
                    std::thread::sleep(std::time::Duration::from_millis(FOREGROUND_POLL_MS));
                }
                is_now_front
            });
            if is_settled {
                Ok(())
            } else {
                Err("視窗帶到前景後又被別的視窗搶回去（例如工坊自己），沒有繼續操作".to_string())
            }
        }
    }

    /// 視窗是不是工坊自己的（不准 agent 把工坊關掉或縮到看不見）
    fn is_own_window(hwnd: HWND) -> bool {
        let mut process_id = 0u32;
        // SAFETY：只讀查詢，process_id 是區域變數
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process_id)) };
        process_id == std::process::id()
    }

    /// 視窗管理：最大化、最小化、還原、關閉（送 WM_CLOSE，程式可以問要不要存檔）、搬位置、調大小
    pub fn window_op(handle: i64, op: &WindowOp) -> Result<(), String> {
        let hwnd = HWND(handle as *mut std::ffi::c_void);
        if matches!(op, WindowOp::Close | WindowOp::Minimize) && is_own_window(hwnd) {
            return Err("這是工坊自己的視窗，不讓 agent 關閉或最小化它".to_string());
        }
        let as_error = |e: windows::core::Error| format!("視窗操作失敗：{e}");
        // SAFETY：hwnd 是剛列出來的視窗；操作失敗只是沒生效
        unsafe {
            match op {
                WindowOp::Maximize => drop(ShowWindow(hwnd, SW_MAXIMIZE)),
                WindowOp::Minimize => drop(ShowWindow(hwnd, SW_MINIMIZE)),
                WindowOp::Restore => drop(ShowWindow(hwnd, SW_RESTORE)),
                WindowOp::Close => PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).map_err(as_error)?,
                WindowOp::Move { left, top } => SetWindowPos(hwnd, None, *left, *top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).map_err(as_error)?,
                WindowOp::Resize { width, height } => SetWindowPos(hwnd, None, 0, 0, *width, *height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE).map_err(as_error)?,
            }
        }
        Ok(())
    }

    /// 螢幕上某一點現在是哪個視窗（最上層視窗的編號與標題）
    pub fn window_at((x, y): (i32, i32)) -> Option<(i64, String)> {
        // SAFETY：只讀查詢
        unsafe {
            let hit = WindowFromPoint(POINT { x, y });
            if hit.0.is_null() {
                return None;
            }
            let root = GetAncestor(hit, GA_ROOT);
            let window = if root.0.is_null() { hit } else { root };
            let mut buffer = [0u16; 256];
            let copied = GetWindowTextW(window, &mut buffer);
            Some((window.0 as i64, String::from_utf16_lossy(&buffer[..copied.max(0) as usize])))
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use super::{Button, KeyPress, WindowOp};

    const UNSUPPORTED: &str = "桌面操作目前只支援 Windows";

    pub struct Click {
        pub x: i32,
        pub y: i32,
        pub button: Button,
        pub is_double: bool,
    }

    pub fn cursor_pos() -> Result<(i32, i32), String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn move_cursor(_point: (i32, i32)) -> Result<(), String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn click(_click: Click) -> Result<(), String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn scroll(_notches: i32) -> Result<(), String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn drag(_from: (i32, i32), _to: (i32, i32)) -> Result<(), String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn type_text(_text: &str) -> Result<(), String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn press_key(_press: &KeyPress) -> Result<(), String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn bring_to_front(_handle: i64) -> Result<(), String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn window_op(_handle: i64, _op: &WindowOp) -> Result<(), String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn window_at(_point: (i32, i32)) -> Option<(i64, String)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(x: f64, y: f64, button: Button, is_double: bool) -> Step {
        Step::Click { x, y, button, is_double, expect_name: None }
    }

    #[test]
    fn steps_are_parsed_with_defaults() {
        let steps = parse_steps(&json!({ "steps": [
            { "action": "focus", "title": "RKDevTool" },
            { "action": "click", "x": 10, "y": 20 },
            { "action": "click", "x": 1, "y": 2, "button": "right", "double": true },
            { "action": "type", "text": "你好" },
            { "action": "key", "key": "Control+A" },
            { "action": "wait", "ms": 500 },
        ] }))
        .unwrap();
        assert_eq!(steps[0], Step::Focus { window: None, title: Some("RKDevTool".to_string()) });
        assert_eq!(steps[1], click(10.0, 20.0, Button::Left, false));
        assert_eq!(steps[2], click(1.0, 2.0, Button::Right, true));
        assert_eq!(steps[5], Step::Wait { ms: 500 });
    }

    #[test]
    fn new_actions_are_parsed() {
        let steps = parse_steps(&json!({ "steps": [
            { "action": "click", "x": 5, "y": 6, "expect_name": "执行" },
            { "action": "click_text", "text": "导出镜像", "ocr_language": "zh-Hans-CN" },
            { "action": "paste", "text": "長文字" },
            { "action": "scroll", "dy": -3 },
            { "action": "scroll", "x": 1, "y": 2, "dy": 5 },
            { "action": "drag", "x": 1, "y": 2, "to_x": 30, "to_y": 40 },
            { "action": "window", "op": "move", "title": "記事本", "left": -100, "top": 50 },
            { "action": "window", "op": "close" },
        ] }))
        .unwrap();
        assert_eq!(steps[0], Step::Click { x: 5.0, y: 6.0, button: Button::Left, is_double: false, expect_name: Some("执行".to_string()) });
        assert_eq!(steps[1], Step::ClickText { text: "导出镜像".to_string(), button: Button::Left, is_double: false, language: Some("zh-Hans-CN".to_string()) });
        assert_eq!(steps[2], Step::Paste { text: "長文字".to_string() });
        assert_eq!(steps[3], Step::Scroll { at: None, notches: -3 });
        assert_eq!(steps[4], Step::Scroll { at: Some((1.0, 2.0)), notches: 5 });
        assert_eq!(steps[5], Step::Drag { from: (1.0, 2.0), to: (30.0, 40.0) });
        assert_eq!(steps[6], Step::Window { op: WindowOp::Move { left: -100, top: 50 }, window: None, title: Some("記事本".to_string()) });
        assert_eq!(steps[7], Step::Window { op: WindowOp::Close, window: None, title: None });
    }

    #[test]
    fn bad_steps_say_which_one_and_why() {
        let error = |steps: Value| parse_steps(&json!({ "steps": steps })).unwrap_err();
        assert!(error(json!([{ "action": "click", "x": 1 }])).starts_with("第 1 步："));
        assert!(error(json!([{ "action": "wait", "ms": 1 }, { "action": "key", "key": "Hyper+X" }])).contains("第 2 步"));
        assert!(error(json!([{ "action": "wait", "ms": 999_999 }])).contains("最多"));
        assert!(error(json!([{ "action": "fly" }])).contains("不認得"));
        assert!(error(json!([])).contains("1 到"));
        assert!(error(json!([{ "action": "scroll", "dy": 0 }])).contains("格"));
        assert!(error(json!([{ "action": "scroll", "x": 1, "dy": 2 }])).contains("一起給"));
        assert!(error(json!([{ "action": "drag", "x": 1, "y": 2 }])).contains("to_x"));
        assert!(error(json!([{ "action": "window", "op": "explode" }])).contains("不認得"));
        assert!(error(json!([{ "action": "window", "op": "resize", "width": 0, "height": 5 }])).contains("大於 0"));
        assert!(error(json!([{ "action": "click_text" }])).contains("text"));
        assert!(parse_steps(&json!({})).is_err());
    }

    #[test]
    fn too_many_steps_are_rejected() {
        let steps: Vec<Value> = (0..=MAX_STEPS).map(|_| json!({ "action": "wait", "ms": 1 })).collect();
        assert!(parse_steps(&json!({ "steps": steps })).is_err());
    }

    #[test]
    fn click_description_names_the_window_underneath() {
        let step = click(10.4, 20.0, Button::Left, true);
        assert_eq!(describe_step(&step, Some("RKDevTool")), "左鍵連點一下 截圖上的 (10, 20)，現在那裡是「RKDevTool」");
        assert_eq!(describe_step(&Step::Key { description: "Enter".to_string() }, None), "按鍵：Enter");
    }

    #[test]
    fn descriptions_tell_the_user_what_will_happen() {
        let named = Step::Click { x: 1.0, y: 2.0, button: Button::Left, is_double: false, expect_name: Some("执行".to_string()) };
        assert!(describe_step(&named, None).contains("名稱要含「执行」"));
        let text = Step::ClickText { text: "导出镜像".to_string(), button: Button::Left, is_double: false, language: None };
        assert!(describe_step(&text, None).contains("文字「导出镜像」"));
        assert!(describe_step(&Step::Scroll { at: None, notches: -2 }, None).contains("往上捲 2 格"));
        assert!(describe_step(&Step::Window { op: WindowOp::Close, window: Some(7), title: None }, None).contains("關閉"));
        assert!(describe_step(&Step::Paste { text: "abc".to_string() }, None).contains("還原你的剪貼簿"));
    }

    #[test]
    fn click_is_refused_when_another_window_is_on_top() {
        assert!(check_click_target(Some(7), Some((7, "RKDevTool".to_string()))).is_ok());
        assert!(check_click_target(None, Some((9, "工坊".to_string()))).is_ok());
        let error = check_click_target(Some(7), Some((9, "工坊".to_string()))).unwrap_err();
        assert!(error.contains("工坊") && error.contains("沒有操作"));
        assert!(check_click_target(Some(7), None).is_err());
    }

    #[test]
    fn unchanged_screen_is_called_out_but_never_retried() {
        assert!(change_note(Some(0.0)).contains("可能沒有生效"));
        assert!(change_note(Some(12.34)).contains("12.3%"));
        assert_eq!(change_note(None), "");
    }

    #[test]
    fn report_defaults_to_cheap_text() {
        assert_eq!(parse_report(&json!({})), Ok(Report::Text));
        assert_eq!(parse_report(&json!({ "report": "none" })), Ok(Report::Silent));
        assert_eq!(parse_report(&json!({ "report": "image" })), Ok(Report::Image));
        assert!(parse_report(&json!({ "report": "video" })).is_err());
    }

    #[test]
    fn only_steps_with_coordinates_need_a_screenshot() {
        assert!(click(1.0, 1.0, Button::Left, false).needs_shot());
        assert!(Step::Drag { from: (0.0, 0.0), to: (1.0, 1.0) }.needs_shot());
        assert!(Step::Scroll { at: Some((1.0, 1.0)), notches: 1 }.needs_shot());
        assert!(!Step::Scroll { at: None, notches: 1 }.needs_shot());
        assert!(!Step::Paste { text: "x".to_string() }.needs_shot());
    }

    #[test]
    fn modifier_bits_map_to_windows_virtual_keys() {
        assert_eq!(modifier_keys(MODIFIER_CTRL | MODIFIER_ALT), vec![0x11, 0x12]);
        assert!(modifier_keys(0).is_empty());
    }
}
