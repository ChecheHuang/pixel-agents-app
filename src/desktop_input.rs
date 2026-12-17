//! 桌面操作（MCP 的 desktop_input 走瀏覽器控制埠來這裡，見 desktop_ops.rs）：把視窗帶到前景、點擊、打字、按鍵、等一下。
//! 一次可以交一批步驟，MCP 那邊會把整批步驟列給使用者確認，同意了才送來執行；
//! dry_run 只回「會做什麼」的說明（含點擊位置現在是哪個視窗），給確認視窗用，不動任何東西。
//! 純計算（解析步驟、說明文字）跟碰系統的部分（`sys`，用 SendInput）分開，前者有單元測試。

use serde_json::Value;

use crate::browser_devtools::{parse_key, KeyPress, MODIFIER_ALT, MODIFIER_CTRL, MODIFIER_META, MODIFIER_SHIFT};
use crate::desktop_capture::{self, to_screen};

const MAX_STEPS: usize = 30;
const MAX_TYPED_CHARS: usize = 2000;
const MAX_WAIT_MS: u64 = 10_000;
// 步驟之間讓程式反應的時間
const STEP_GAP_MS: u64 = 120;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Step {
    Focus { window: Option<i64>, title: Option<String> },
    Click { x: f64, y: f64, button: Button, is_double: bool },
    Type { text: String },
    Key { description: String },
    Wait { ms: u64 },
}

fn parse_button(name: &str) -> Result<Button, String> {
    match name {
        "left" => Ok(Button::Left),
        "right" => Ok(Button::Right),
        "middle" => Ok(Button::Middle),
        other => Err(format!("button 只能是 left、right、middle，不是「{other}」")),
    }
}

fn parse_step(step: &Value) -> Result<Step, String> {
    let action = step.get("action").and_then(Value::as_str).ok_or("每個步驟都要有 action（focus、click、type、key、wait）")?;
    match action {
        "focus" => {
            let window = step.get("window").and_then(Value::as_i64);
            let title = step.get("title").and_then(Value::as_str).filter(|title| !title.trim().is_empty()).map(str::to_owned);
            if window.is_none() && title.is_none() {
                return Err("focus 要給 window（編號）或 title（標題片段）".to_string());
            }
            Ok(Step::Focus { window, title })
        }
        "click" => {
            let (x, y) = (step.get("x").and_then(Value::as_f64), step.get("y").and_then(Value::as_f64));
            let button = parse_button(step.get("button").and_then(Value::as_str).unwrap_or("left"))?;
            match (x, y) {
                (Some(x), Some(y)) => Ok(Step::Click { x, y, button, is_double: step.get("double").and_then(Value::as_bool).unwrap_or(false) }),
                _ => Err("click 要給 x 與 y（截圖上看到的像素座標）".to_string()),
            }
        }
        "type" => {
            let text = step.get("text").and_then(Value::as_str).filter(|text| !text.is_empty()).ok_or("type 要給 text")?;
            if text.chars().count() > MAX_TYPED_CHARS {
                return Err(format!("一次最多打 {MAX_TYPED_CHARS} 字"));
            }
            Ok(Step::Type { text: text.to_owned() })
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
        other => Err(format!("不認得的 action「{other}」（可用 focus、click、type、key、wait）")),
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

/// 一個步驟的說明文字（純計算）；click 的 under 是那個位置現在是哪個視窗
fn describe_step(step: &Step, under: Option<&str>) -> String {
    match step {
        Step::Focus { window, title } => format!("把視窗帶到前景：{}", title.clone().unwrap_or_else(|| format!("編號 {}", window.unwrap_or_default()))),
        Step::Click { x, y, button, is_double } => {
            let place = under.map(|title| format!("，現在那裡是「{title}」")).unwrap_or_default();
            format!("{}{}點一下 截圖上的 ({}, {}){place}", button_text(*button), if *is_double { "連" } else { "" }, x.round(), y.round())
        }
        Step::Type { text } => format!("打字：{text}"),
        Step::Key { description } => format!("按鍵：{description}"),
        Step::Wait { ms } => format!("等 {ms} 毫秒"),
    }
}

/// 要執行的步驟轉成螢幕座標後的說明（給確認視窗）。不動任何東西
fn describe(steps: &[Step]) -> Result<String, String> {
    let shot = desktop_capture::last_shot();
    let lines = steps
        .iter()
        .enumerate()
        .map(|(index, step)| {
            let under = match (step, &shot) {
                (Step::Click { x, y, .. }, Some(shot)) => desktop_capture::current_origin(shot).ok().and_then(|origin| sys::window_title_at(to_screen((*x, *y), origin, shot.scale))),
                _ => None,
            };
            format!("{}. {}", index + 1, describe_step(step, under.as_deref()))
        })
        .collect::<Vec<_>>();
    Ok(lines.join("\n"))
}

/// desktop_input：dry_run 只回說明；否則照順序執行
pub fn run(args: &Value) -> Result<String, String> {
    let steps = parse_steps(args)?;
    if args.get("dry_run").and_then(Value::as_bool).unwrap_or(false) {
        return describe(&steps);
    }
    let needs_shot = steps.iter().any(|step| matches!(step, Step::Click { .. }));
    let shot = desktop_capture::last_shot();
    if needs_shot && shot.is_none() {
        return Err("要點擊前先用 desktop_screenshot 截一張圖，座標是照那張圖算的".to_string());
    }
    steps.iter().enumerate().try_for_each(|(index, step)| {
        execute(step, shot.as_ref()).map_err(|e| format!("第 {} 步（{}）失敗：{e}。前面的步驟已經做了", index + 1, describe_step(step, None)))?;
        std::thread::sleep(std::time::Duration::from_millis(STEP_GAP_MS));
        Ok::<(), String>(())
    })?;
    Ok(format!("已照順序做完 {} 個步驟。用 desktop_screenshot 看結果。", steps.len()))
}

fn execute(step: &Step, shot: Option<&desktop_capture::Shot>) -> Result<(), String> {
    match step {
        Step::Focus { window, title } => {
            let args = serde_json::json!({ "window": window, "title": title });
            let windows = desktop_capture::sys::list_windows()?;
            let handle = match (window, title) {
                (Some(handle), _) => windows.iter().find(|candidate| candidate.handle == *handle),
                (None, Some(title)) => Some(desktop_capture::pick_by_title(&windows, title)?),
                _ => None,
            }
            .map(|candidate| candidate.handle)
            .ok_or_else(|| format!("找不到要帶到前景的視窗：{args}"))?;
            sys::bring_to_front(handle)
        }
        Step::Click { x, y, button, is_double } => {
            let shot = shot.ok_or("沒有截圖可以換算座標")?;
            let origin = desktop_capture::current_origin(shot)?;
            let (screen_x, screen_y) = to_screen((*x, *y), origin, shot.scale);
            sys::click(sys::Click { x: screen_x, y: screen_y, button: *button, is_double: *is_double })
        }
        Step::Type { text } => sys::type_text(text),
        Step::Key { description } => sys::press_key(&parse_key(description)?),
        Step::Wait { ms } => {
            std::thread::sleep(std::time::Duration::from_millis(*ms));
            Ok(())
        }
    }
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
    use super::{modifier_keys, Button, KeyPress};
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
        MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT, MOUSE_EVENT_FLAGS, VIRTUAL_KEY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetWindowTextW, IsIconic, SetCursorPos, SetForegroundWindow, ShowWindow, WindowFromPoint, GA_ROOT, SW_RESTORE,
    };

    // 按下與放開之間、點兩下之間的間隔：太快有些程式會漏掉
    const CLICK_GAP_MS: u64 = 40;
    const DOUBLE_CLICK_GAP_MS: u64 = 80;
    const KEY_GAP_MS: u64 = 8;
    const VK_MENU: u16 = 0x12;
    // 沒反應時給程式一點時間再重送，不要無限等
    const FOREGROUND_SETTLE_MS: u64 = 150;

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

    fn mouse_input(flags: MOUSE_EVENT_FLAGS) -> INPUT {
        INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
    }

    pub fn click(Click { x, y, button, is_double }: Click) -> Result<(), String> {
        // SAFETY：只是移動游標
        unsafe { SetCursorPos(x, y) }.map_err(|e| format!("移不動游標：{e}"))?;
        std::thread::sleep(std::time::Duration::from_millis(CLICK_GAP_MS));
        let (down, up) = match button {
            Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            Button::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        };
        (0..if is_double { 2 } else { 1 }).try_for_each(|round| {
            if round > 0 {
                std::thread::sleep(std::time::Duration::from_millis(DOUBLE_CLICK_GAP_MS));
            }
            send(&[mouse_input(down)])?;
            std::thread::sleep(std::time::Duration::from_millis(CLICK_GAP_MS));
            send(&[mouse_input(up)])
        })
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
            if is_front {
                Ok(())
            } else {
                Err("Windows 不讓切到那個視窗（可能是系統管理員權限的程式）".to_string())
            }
        }
    }

    /// 螢幕上某一點現在是哪個視窗（最上層視窗的標題）
    pub fn window_title_at((x, y): (i32, i32)) -> Option<String> {
        // SAFETY：只讀查詢
        unsafe {
            let hit = WindowFromPoint(POINT { x, y });
            let root = GetAncestor(hit, GA_ROOT);
            let mut buffer = [0u16; 256];
            let copied = GetWindowTextW(if root.0.is_null() { hit } else { root }, &mut buffer);
            let title = String::from_utf16_lossy(&buffer[..copied.max(0) as usize]);
            (!title.is_empty()).then_some(title)
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use super::{Button, KeyPress};

    const UNSUPPORTED: &str = "桌面操作目前只支援 Windows";

    pub struct Click {
        pub x: i32,
        pub y: i32,
        pub button: Button,
        pub is_double: bool,
    }

    pub fn click(_click: Click) -> Result<(), String> {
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

    pub fn window_title_at(_point: (i32, i32)) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        assert_eq!(steps[1], Step::Click { x: 10.0, y: 20.0, button: Button::Left, is_double: false });
        assert_eq!(steps[2], Step::Click { x: 1.0, y: 2.0, button: Button::Right, is_double: true });
        assert_eq!(steps[5], Step::Wait { ms: 500 });
    }

    #[test]
    fn bad_steps_say_which_one_and_why() {
        let error = |steps: Value| parse_steps(&json!({ "steps": steps })).unwrap_err();
        assert!(error(json!([{ "action": "click", "x": 1 }])).starts_with("第 1 步："));
        assert!(error(json!([{ "action": "wait", "ms": 1 }, { "action": "key", "key": "Hyper+X" }])).contains("第 2 步"));
        assert!(error(json!([{ "action": "wait", "ms": 999_999 }])).contains("最多"));
        assert!(error(json!([{ "action": "fly" }])).contains("不認得"));
        assert!(error(json!([])).contains("1 到"));
        assert!(parse_steps(&json!({})).is_err());
    }

    #[test]
    fn too_many_steps_are_rejected() {
        let steps: Vec<Value> = (0..=MAX_STEPS).map(|_| json!({ "action": "wait", "ms": 1 })).collect();
        assert!(parse_steps(&json!({ "steps": steps })).is_err());
    }

    #[test]
    fn click_description_names_the_window_underneath() {
        let step = Step::Click { x: 10.4, y: 20.0, button: Button::Left, is_double: true };
        assert_eq!(describe_step(&step, Some("RKDevTool")), "左鍵連點一下 截圖上的 (10, 20)，現在那裡是「RKDevTool」");
        assert_eq!(describe_step(&Step::Key { description: "Enter".to_string() }, None), "按鍵：Enter");
    }

    #[test]
    fn modifier_bits_map_to_windows_virtual_keys() {
        assert_eq!(modifier_keys(MODIFIER_CTRL | MODIFIER_ALT), vec![0x11, 0x12]);
        assert!(modifier_keys(0).is_empty());
    }
}
