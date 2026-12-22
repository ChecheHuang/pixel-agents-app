//! 工坊 plugin（`--plugin-dir <app_dir>/plugin`）的兩個 hook：SessionStart 的繁中指示、PreToolUse（Bash）的 cargo 輸出裁切。
//! 以前是 `node "<plugin>/hooks/*.js"`，拿掉內附的 Node 後改由 Rust 的 hook 程式執行（`pixel-agents-hook plugin <名稱>`，
//! 實作在 crates/server 的 hooks/plugin.rs）。
//!
//! 執行檔放在 plugin 自己的 `bin/` 裡，每次啟動由工坊放（內容一樣就不動），不放 `~/.pixel-agents/hooks/`：
//! - 那裡是 server 在使用者同意後才放、寫進 `~/.claude/settings.json` 的那份，使用者關掉 hook 時會跟著收；
//!   plugin 的 hook 不經同意流程、只給工坊開的 Claude 用，要無條件可用，跟著 plugin 走才不會互相牽動。
//! - hooks.json 用 `${CLAUDE_PLUGIN_ROOT}` 指路徑，plugin 資料夾搬家或開發版用別的 LOCALAPPDATA 都不用改。
//! - 當客戶端的工坊（多開、quick-swap 的新版）也會放：從舊的 Node 版換上來時，舊版不會放這支程式。
//!
//! 找不到 hook 程式（開發版沒先編 `pixel-agents-hook`）時 hooks.json 寫成空的：沒有 hook 只是少了繁中指示與裁切，
//! 指向不存在的程式則是每個事件都讓 Claude 顯示 hook 錯誤。

use std::path::{Path, PathBuf};

use pixel_agents_server::hooks::install::{copy_executable, CopyExecutable};

use crate::backend::HOOK_BINARY_NAME;

/// hooks.json 的樣板：`{hook}` 換成這個平台的執行檔名稱（Windows 要帶 .exe）
const HOOKS_TEMPLATE: &str = include_str!("../plugin/hooks/hooks.json");
const HOOK_PLACEHOLDER: &str = "{hook}";
const NO_HOOKS: &str = "{ \"hooks\": {} }\n";
pub const HOOKS_JSON_PATH: &str = "hooks/hooks.json";
const BIN_DIR: &str = "bin";

/// plugin 資料夾裡 hook 程式的位置
pub fn binary_path(plugin_dir: &Path) -> PathBuf {
    plugin_dir.join(BIN_DIR).join(HOOK_BINARY_NAME)
}

/// hooks.json 的內容（純計算）：程式在才指向它，不在就不掛任何 hook
pub fn hooks_json(has_binary: bool) -> String {
    if has_binary {
        HOOKS_TEMPLATE.replace(HOOK_PLACEHOLDER, HOOK_BINARY_NAME)
    } else {
        NO_HOOKS.to_string()
    }
}

/// 把 hook 程式放進 plugin 的 bin/，再寫對應的 hooks.json。會碰檔案（第一次約幾 MB 的複製），呼叫端放在背景執行緒。
/// 放不進去（例如 Windows 上舊檔正在執行且改名也失敗）就沿用現有的那份
pub fn sync(plugin_dir: &Path, source: Option<&Path>) {
    let target = binary_path(plugin_dir);
    if let Some(source) = source {
        let placed = target
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| copy_executable(CopyExecutable { source, target: &target }));
        if let Err(e) = placed {
            eprintln!("[plugin] 放不進 {}，沿用現有的：{e}", target.display());
        }
    } else {
        eprintln!("[plugin] 找不到 {HOOK_BINARY_NAME}，plugin 的 hook 這次不掛（開發版要先 cargo build -p pixel-agents-server --bin pixel-agents-hook）");
    }
    if crate::write_file(&plugin_dir.join(HOOKS_JSON_PATH), &hooks_json(target.is_file())).is_none() {
        eprintln!("[plugin] 寫不了 {}", plugin_dir.join(HOOKS_JSON_PATH).display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commands(json: &str) -> Vec<String> {
        let value: serde_json::Value = serde_json::from_str(json).expect("hooks.json 要是合法的 JSON");
        value["hooks"]
            .as_object()
            .expect("要有 hooks 物件")
            .values()
            .flat_map(|groups| groups.as_array().cloned().unwrap_or_default())
            .flat_map(|group| group["hooks"].as_array().cloned().unwrap_or_default())
            .filter_map(|hook| hook["command"].as_str().map(str::to_string))
            .collect()
    }

    #[test]
    fn hooks_run_the_rust_program_in_the_plugin_folder() {
        let commands = commands(&hooks_json(true));
        assert_eq!(
            commands,
            [
                format!("\"${{CLAUDE_PLUGIN_ROOT}}/bin/{HOOK_BINARY_NAME}\" plugin zh-tw-context"),
                format!("\"${{CLAUDE_PLUGIN_ROOT}}/bin/{HOOK_BINARY_NAME}\" plugin trim-build-output"),
            ]
        );
        // 子指令名稱要跟 hook 程式認得的一致
        assert!(commands[0].ends_with(pixel_agents_server::hooks::plugin::ZH_TW_CONTEXT));
        assert!(commands[1].ends_with(pixel_agents_server::hooks::plugin::TRIM_BUILD_OUTPUT));
        assert!(commands.iter().all(|command| !command.contains("node")), "{commands:?}");
    }

    #[test]
    fn no_program_means_no_hooks_instead_of_broken_ones() {
        assert!(commands(&hooks_json(false)).is_empty());
    }

    #[test]
    fn sync_places_the_program_and_points_hooks_json_at_it() {
        let root = std::env::temp_dir().join(format!("pa-plugin-hook-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let plugin = root.join("plugin");

        sync(&plugin, None);
        assert!(commands(&std::fs::read_to_string(plugin.join(HOOKS_JSON_PATH)).unwrap()).is_empty());

        let source = root.join("source-hook");
        std::fs::write(&source, b"hook program").unwrap();
        sync(&plugin, Some(&source));
        assert_eq!(std::fs::read(binary_path(&plugin)).unwrap(), b"hook program");
        assert_eq!(commands(&std::fs::read_to_string(plugin.join(HOOKS_JSON_PATH)).unwrap()).len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }
}
