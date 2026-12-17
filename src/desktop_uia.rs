//! Windows UI Automation：讀螢幕某一點底下的元件名稱（按鈕上的字等），desktop_input 的 click 用 expect_name 擋「點錯按鈕」。
//! 純計算（名稱比對）跟碰系統的部分（`sys`）分開，前者有單元測試。常駐成本為 0：只在點擊前查一次。

/// 視窗裡一個有名字的元件：類型（「按鈕」「文字」等，系統語言）、名稱、螢幕座標的範圍（左、上、右、下）
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct UiElement {
    pub kind: String,
    pub name: String,
    pub rect: (i32, i32, i32, i32),
}

/// 視窗裡看得到、有名字的元件（最多掃 MAX_SCANNED 個；瀏覽器這類巨大的樹會被截斷）
pub(crate) fn elements_of(window: i64) -> Result<Vec<UiElement>, String> {
    sys::elements_of(window)
}

/// 往上看幾層父元件：XAML 等新式介面的按鈕，點到的常是裡面的文字，名稱在上一層
const PARENT_LEVELS: usize = 2;
/// 讀整個視窗的元件時最多掃幾個：每個元件要跨程序查幾次，瀏覽器這類上千個元件的樹會慢到不能用
const MAX_SCANNED: i32 = 500;

/// 預期的名稱有沒有出現在這些元件名稱裡（純計算）：不分大小寫、忽略空白與快捷鍵底線符號（&）。
/// 讀不到名稱（空清單）一律算不符：舊式程式常讀不到，寧可不點
pub(crate) fn name_matches(expected: &str, actual_names: &[String]) -> bool {
    let squash = |text: &str| text.chars().filter(|ch| !ch.is_whitespace() && *ch != '&').flat_map(char::to_lowercase).collect::<String>();
    let expected = squash(expected);
    !expected.is_empty() && actual_names.iter().map(|name| squash(name)).any(|name| name.contains(&expected))
}

/// 螢幕座標底下的元件與它上面幾層的名稱（由內而外，空名稱略過）
pub(crate) fn names_at(point: (i32, i32)) -> Result<Vec<String>, String> {
    sys::names_at(point)
}

/// click 的 expect_name 檢查：符合回 Ok，不符回說明（附上實際讀到的名稱，agent 才知道該改成什麼）
pub(crate) fn check_expected_name(expected: &str, point: (i32, i32)) -> Result<(), String> {
    let names = names_at(point)?;
    if name_matches(expected, &names) {
        return Ok(());
    }
    let seen = if names.is_empty() { "讀不到任何名稱（這個程式可能不支援 UI Automation）".to_string() } else { format!("讀到的名稱：{}", names.join("、")) };
    Err(format!("那個位置的元件名稱不含「{expected}」（{seen}），所以沒有點擊"))
}

#[cfg(windows)]
mod sys {
    use super::{UiElement, MAX_SCANNED, PARENT_LEVELS};
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, TreeScope_Descendants};

    pub fn elements_of(window: i64) -> Result<Vec<UiElement>, String> {
        let as_error = |e: windows::core::Error| format!("UI Automation 讀不到視窗：{e}");
        // SAFETY：COM 初始化每個執行緒要做一次；已經初始化過會回「已初始化」，不是錯誤，忽略即可
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // SAFETY：以下都是 UI Automation 的只讀查詢，物件在這個函式結束時由 windows crate 釋放
        unsafe {
            let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(as_error)?;
            let root = automation.ElementFromHandle(HWND(window as *mut std::ffi::c_void)).map_err(as_error)?;
            let everything = automation.CreateTrueCondition().map_err(as_error)?;
            let found = root.FindAll(TreeScope_Descendants, &everything).map_err(as_error)?;
            let count = found.Length().map_err(as_error)?.min(MAX_SCANNED);
            Ok((0..count)
                .filter_map(|at| {
                    let element = found.GetElement(at).ok()?;
                    if element.CurrentIsOffscreen().is_ok_and(|is_offscreen| is_offscreen.as_bool()) {
                        return None;
                    }
                    let name = element.CurrentName().ok()?.to_string();
                    if name.trim().is_empty() {
                        return None;
                    }
                    let kind = element.CurrentLocalizedControlType().map(|kind| kind.to_string()).unwrap_or_default();
                    let rect = element.CurrentBoundingRectangle().ok()?;
                    Some(UiElement { kind, name, rect: (rect.left, rect.top, rect.right, rect.bottom) })
                })
                .collect())
        }
    }

    pub fn names_at((x, y): (i32, i32)) -> Result<Vec<String>, String> {
        let as_error = |e: windows::core::Error| format!("UI Automation 讀不到元件：{e}");
        // SAFETY：COM 初始化每個執行緒要做一次；已經初始化過會回「已初始化」，不是錯誤，忽略即可
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // SAFETY：以下都是 UI Automation 的只讀查詢，物件在這個函式結束時由 windows crate 釋放
        unsafe {
            let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(as_error)?;
            let walker = automation.ControlViewWalker().map_err(as_error)?;
            let mut names = Vec::new();
            let mut current = automation.ElementFromPoint(POINT { x, y }).ok();
            for _ in 0..=PARENT_LEVELS {
                let Some(element) = current else { break };
                if let Ok(name) = element.CurrentName() {
                    let name = name.to_string();
                    if !name.trim().is_empty() {
                        names.push(name);
                    }
                }
                current = walker.GetParentElement(&element).ok();
            }
            Ok(names)
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use super::UiElement;

    pub fn elements_of(_window: i64) -> Result<Vec<UiElement>, String> {
        Err("UI Automation 目前只支援 Windows".to_string())
    }

    pub fn names_at(_point: (i32, i32)) -> Result<Vec<String>, String> {
        Err("UI Automation 目前只支援 Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn name_must_appear_ignoring_case_space_and_accelerator_marks() {
        assert!(name_matches("执行", &names(&["执行(&E)"])));
        assert!(name_matches("run all", &names(&["Run  All Tests"])));
        assert!(name_matches("保存", &names(&["", "工具列", "保存"])));
        assert!(!name_matches("格式化", &names(&["执行"])));
    }

    #[test]
    fn unreadable_names_never_match() {
        assert!(!name_matches("执行", &[]));
        assert!(!name_matches("  ", &names(&["执行"])));
    }
}
