//! 檔案面板「🧩 技能」頁籤（前端是 skills-panel.js）：列出某個資料夾裡的 Claude 能用的 skill。
//! 來源：這個專案的 `.claude/skills`、使用者的 `~/.claude/skills`（BMAD 另外分一組）、工坊自己帶的外掛、
//! 已安裝而且啟用的 Claude Code 外掛。只讀每個 SKILL.md 開頭的名稱與說明，打開頁籤時才掃（掃一次只是幾十個小檔案）。
//! 也列出這個資料夾的 Claude 會載入的 MCP server（只讀設定檔、不啟動 server）：只給名稱、來源、連線方式，
//! 不給指令參數與環境變數（那裡常放 API 金鑰）。claude.ai 上連的連接器不在本機設定裡，列不出來。

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const SKILLS_DIR: &str = ".claude/skills";
const SKILL_FILE: &str = "SKILL.md";
// 工坊自己帶的外掛（main.rs 的 PLUGIN_DIR，名稱在 plugin.json）
const APP_PLUGIN_DIR: &str = "plugin";
const APP_PLUGIN_NAME: &str = "pixel-agents-app";
// BMAD 的模組中繼資料（bmod-*）說明寫「永遠不要呼叫」，不列
const HIDDEN_PREFIX: &str = "bmod-";
const BMAD_PREFIX: &str = "bmad";

/// 一個 skill 在清單上的樣子
#[derive(Debug, PartialEq)]
struct Skill {
    name: String,
    description: String,
}

/// YAML 字串值：去掉引號（單引號字串裡的 '' 是一個單引號）（純計算）
fn unquote(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'') {
        return value[1..value.len() - 1].replace("''", "'");
    }
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        return value[1..value.len() - 1].replace("\\\"", "\"");
    }
    value.to_string()
}

/// SKILL.md 開頭（--- 之間）的 name 與 description（純計算）；description 可以是單行、加引號、或 > ／ | 的多行寫法
fn frontmatter(text: &str) -> Option<Skill> {
    let mut lines = text.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    let header: Vec<&str> = lines.take_while(|line| line.trim() != "---").collect();
    let value_of = |key: &str| -> Option<String> {
        let index = header.iter().position(|line| line.starts_with(&format!("{key}:")))?;
        let raw = header[index][key.len() + 1..].trim();
        if !raw.starts_with('>') && !raw.starts_with('|') {
            return Some(unquote(raw));
        }
        // 多行：接下來縮排的那幾行
        let block: Vec<&str> = header[index + 1..].iter().take_while(|line| line.starts_with(' ') || line.is_empty()).map(|line| line.trim()).collect();
        Some(block.join(" ").trim().to_string())
    };
    Some(Skill { name: value_of("name")?, description: value_of("description").unwrap_or_default() })
}

/// 清單上分哪一組（純計算）：project 專案、personal 個人、bmad、plugin 外掛；BMAD 不管裝在專案還是個人都歸 BMAD 組
fn group_of(scope: &str, name: &str) -> &'static str {
    match scope {
        "plugin" => "plugin",
        _ if name.starts_with(BMAD_PREFIX) => "bmad",
        "project" => "project",
        _ => "personal",
    }
}

/// 同一個指令只留第一個（純計算）：專案的排在前面，跟 Claude Code 一樣同名時專案的優先
fn unique_by_command(skills: Vec<Value>) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    skills.into_iter().filter(|skill| seen.insert(skill["command"].as_str().unwrap_or_default().to_string())).collect()
}

/// 呼叫時打的指令（純計算）：外掛的要加外掛名稱
fn command_of(prefix: Option<&str>, name: &str) -> String {
    match prefix {
        Some(prefix) => format!("/{prefix}:{name}"),
        None => format!("/{name}"),
    }
}

/// 掃一個 skills 資料夾：每個子資料夾的 SKILL.md
fn scan(dir: &Path, scope: &str, prefix: Option<&str>) -> Vec<Value> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<Value> = entries
        .flatten()
        .filter_map(|entry| {
            let text = std::fs::read_to_string(entry.path().join(SKILL_FILE)).ok()?;
            let skill = frontmatter(&text)?;
            if skill.name.starts_with(HIDDEN_PREFIX) {
                return None;
            }
            let group = group_of(scope, &skill.name);
            Some(json!({
                "name": skill.name,
                "command": command_of(prefix, &skill.name),
                "description": skill.description,
                "group": group,
                "path": entry.path().join(SKILL_FILE).to_string_lossy(),
                // 右鍵刪除只開放自己放的（專案、個人）；外掛與 BMAD 由各自的安裝程式管，刪了更新時會再裝回來
                "isDeletable": matches!(group, "project" | "personal"),
            }))
        })
        .collect();
    found.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    found
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

/// 已安裝而且啟用的 Claude Code 外掛：(外掛名稱, 外掛資料夾)
fn installed_plugin_dirs(home: &Path) -> Vec<(String, PathBuf)> {
    let read = |path: PathBuf| std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let Some(installed) = read(home.join(".claude/plugins/installed_plugins.json")) else { return Vec::new() };
    let enabled = read(home.join(".claude/settings.json")).map(|settings| settings["enabledPlugins"].clone()).unwrap_or(Value::Null);
    installed["plugins"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| enabled[key.as_str()].as_bool().unwrap_or(false))
        .filter_map(|(key, installs)| Some((key.split('@').next()?.to_string(), PathBuf::from(installs.get(0)?["installPath"].as_str()?))))
        .collect()
}

// ---- MCP server ----

/// 設定裡的 mcpServers → [(名稱, 連線方式)]（純計算）；連線方式只說是本機程式還是網址，不帶任何參數
fn servers_of(config: &Value) -> Vec<(String, &'static str)> {
    let mut found: Vec<(String, &'static str)> = config["mcpServers"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, server)| {
            let transport = match server["type"].as_str() {
                Some("http") | Some("sse") => "網址",
                _ if server.get("url").is_some() => "網址",
                _ => "本機程式",
            };
            (name.clone(), transport)
        })
        .collect();
    found.sort();
    found
}

/// ~/.claude.json 裡專案的鍵有時用正斜線、有時用反斜線：比對前統一（純計算）
fn same_path(a: &str, b: &str) -> bool {
    let normalize = |path: &str| path.replace('\\', "/").trim_end_matches('/').to_lowercase();
    normalize(a) == normalize(b)
}

/// 依 Claude Code 的優先順序合併，同名只留第一個（純計算）：只有你的專案設定 > 專案共用的 .mcp.json > 個人設定；外掛的名稱前面有外掛名，不會撞名
fn mcp_entries(sources: Vec<(&'static str, Vec<(String, &'static str)>)>) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    sources
        .into_iter()
        .flat_map(|(source, servers)| servers.into_iter().map(move |(name, transport)| (source, name, transport)))
        .filter(|(_, name, _)| seen.insert(name.clone()))
        .map(|(source, name, transport)| json!({ "name": name, "kind": "mcp", "group": "mcp", "description": format!("{source}・{transport}") }))
        .collect()
}

fn read_json(path: &Path) -> Value {
    std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null)
}

/// 這個資料夾的 Claude 會載入的 MCP server
fn mcp_servers(project: &Path, home: Option<&Path>) -> Vec<Value> {
    let user_config = home.map(|home| read_json(&home.join(".claude.json"))).unwrap_or(Value::Null);
    let project_key = project.to_string_lossy();
    let local = user_config["projects"].as_object().into_iter().flatten().find(|(key, _)| same_path(key, &project_key)).map(|(_, value)| servers_of(value)).unwrap_or_default();
    let app_plugin = crate::platform::app_dir().map(|dir| servers_of(&read_json(&dir.join(APP_PLUGIN_DIR).join(".mcp.json")))).unwrap_or_default();
    let plugins: Vec<(String, &'static str)> = home
        .map(installed_plugin_dirs)
        .unwrap_or_default()
        .iter()
        .flat_map(|(plugin, dir)| servers_of(&read_json(&dir.join(".mcp.json"))).into_iter().map(move |(name, transport)| (format!("{plugin}:{name}"), transport)))
        .collect();
    mcp_entries(vec![
        ("這個專案（只有你）", local),
        ("這個專案（.mcp.json）", servers_of(&read_json(&project.join(".mcp.json")))),
        ("個人設定", servers_of(&user_config)),
        ("工坊", app_plugin),
        ("外掛", plugins),
    ])
}

/// 這個資料夾的 Claude 能用的 skill 與 MCP server：
/// skill 是 { name, command, description, group, path: SKILL.md 的完整路徑, isDeletable }，MCP 是 { name, kind: "mcp", group: "mcp", description: 來源與連線方式 }
#[tauri::command]
pub async fn skills_list(dir: String) -> Result<Vec<Value>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let project = PathBuf::from(&dir);
        let home = home_dir();
        // 在家目錄開的 session：專案的 skills 就是個人的那一份，不重複列
        let is_home = home.as_ref().is_some_and(|home| home == &project);
        let project_skills = if is_home { Vec::new() } else { scan(&project.join(SKILLS_DIR), "project", None) };
        let personal = home.as_ref().map(|home| scan(&home.join(SKILLS_DIR), "personal", None)).unwrap_or_default();
        let app_plugin = crate::platform::app_dir().map(|dir| scan(&dir.join(APP_PLUGIN_DIR).join("skills"), "plugin", Some(APP_PLUGIN_NAME))).unwrap_or_default();
        let plugins: Vec<Value> = home.as_ref().map(|home| installed_plugin_dirs(home)).unwrap_or_default().iter().flat_map(|(name, path)| scan(&path.join("skills"), "plugin", Some(name))).collect();
        let skills = unique_by_command(project_skills.into_iter().chain(personal).chain(app_plugin).chain(plugins).collect());
        Ok(skills.into_iter().chain(mcp_servers(&project, home.as_deref())).collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---- 右鍵選單：開啟、在檔案總管顯示、刪除 ----

/// 只接受 SKILL.md 本身（前端傳來的路徑，不讓它變成開任意檔案的指令）
fn skill_file(path: &str) -> Result<PathBuf, String> {
    let file = PathBuf::from(path);
    if file.file_name().and_then(|name| name.to_str()) != Some(SKILL_FILE) || !file.is_file() {
        return Err(format!("不是 skill 的說明檔：{path}"));
    }
    Ok(file)
}

/// 要刪的 skill 資料夾（純計算，路徑都已經 canonicalize）：SKILL.md 所在的資料夾，而且要直接放在允許的 skills 資料夾底下
fn folder_to_delete(skill_file: &Path, roots: &[PathBuf]) -> Result<PathBuf, String> {
    let folder = skill_file.parent().ok_or("找不到 skill 的資料夾")?;
    let parent = folder.parent().ok_or("找不到 skill 的資料夾")?;
    if !roots.iter().any(|root| root == parent) {
        return Err("只能刪這個專案或你個人的 skill（外掛與 BMAD 的由各自的安裝程式管理）".into());
    }
    Ok(folder.to_path_buf())
}

#[tauri::command]
pub async fn skill_open(path: String) -> Result<(), String> {
    crate::git::open_url(&skill_file(&path)?.to_string_lossy())
}

#[tauri::command]
pub async fn skill_reveal(path: String) -> Result<(), String> {
    crate::pages::reveal_in_folder(&skill_file(&path)?)
}

/// 右鍵「刪除」：整個 skill 資料夾移到資源回收筒（刪錯了還拿得回來）。
/// 只刪 dir 這個專案的 .claude/skills 或 ~/.claude/skills 直接底下的資料夾，BMAD 不刪；連結（symlink／junction）不刪，免得動到別處的原始檔
#[tauri::command]
pub async fn skill_delete(dir: String, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let file = skill_file(&path)?;
        let text = std::fs::read_to_string(&file).map_err(|e| format!("讀不到 skill：{e}"))?;
        if frontmatter(&text).is_some_and(|skill| skill.name.starts_with(BMAD_PREFIX)) {
            return Err("BMAD 的 skill 由 BMAD 安裝程式管理，請用它移除".into());
        }
        let folder = file.parent().ok_or("找不到 skill 的資料夾")?;
        if std::fs::symlink_metadata(folder).map_err(|e| e.to_string())?.file_type().is_symlink() {
            return Err("這個 skill 是連結到別處的資料夾，請到原本的位置刪".into());
        }
        let roots: Vec<PathBuf> = [Some(PathBuf::from(&dir).join(SKILLS_DIR)), home_dir().map(|home| home.join(SKILLS_DIR))]
            .into_iter()
            .flatten()
            .filter_map(|root| root.canonicalize().ok())
            .collect();
        let canonical = file.canonicalize().map_err(|e| e.to_string())?;
        let target = folder_to_delete(&canonical, &roots)?;
        trash::delete(&target).map_err(|e| format!("移到資源回收筒失敗：{e}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_single_line_and_quoted_descriptions() {
        let plain = frontmatter("---\nname: ask-me\ndescription: 確認不確定的決策\n---\n# 內容").unwrap();
        assert_eq!(plain, Skill { name: "ask-me".into(), description: "確認不確定的決策".into() });
        let quoted = frontmatter("---\nname: bmad-agent-pm\ndescription: 'John''s 產品經理'\n---").unwrap();
        assert_eq!(quoted.description, "John's 產品經理");
    }

    #[test]
    fn reads_folded_multiline_descriptions() {
        let text = "---\nname: release\ndescription: >\n  重新打包並發布\n  工坊\nallowed-tools: Bash\n---\n";
        assert_eq!(frontmatter(text).unwrap().description, "重新打包並發布 工坊");
    }

    #[test]
    fn files_without_frontmatter_or_name_are_skipped() {
        assert!(frontmatter("# 只有內容").is_none());
        assert!(frontmatter("---\ndescription: 沒有名字\n---").is_none());
    }

    #[test]
    fn same_command_is_listed_once_project_first() {
        let skills = vec![json!({ "command": "/bmad", "group": "bmad", "from": "project" }), json!({ "command": "/bmad", "group": "bmad", "from": "personal" }), json!({ "command": "/release" })];
        let unique = unique_by_command(skills);
        assert_eq!(unique.len(), 2);
        assert_eq!(unique[0]["from"], "project");
    }

    #[test]
    fn mcp_servers_show_only_name_and_transport() {
        let config = json!({ "mcpServers": { "hackmd": { "command": "npx", "args": ["secret-token"], "env": { "KEY": "x" } }, "remote": { "type": "http", "url": "https://x/?key=secret" } } });
        assert_eq!(servers_of(&config), vec![("hackmd".to_string(), "本機程式"), ("remote".to_string(), "網址")]);
        let entries = mcp_entries(vec![("個人設定", servers_of(&config))]);
        assert!(!entries.iter().any(|entry| entry.to_string().contains("secret")));
    }

    #[test]
    fn mcp_local_project_wins_over_personal() {
        let entries = mcp_entries(vec![("這個專案（只有你）", vec![("chrome-devtools".to_string(), "本機程式")]), ("個人設定", vec![("chrome-devtools".to_string(), "本機程式"), ("pencil".to_string(), "本機程式")])]);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["description"], "這個專案（只有你）・本機程式");
    }

    #[test]
    fn project_paths_match_either_slash() {
        assert!(same_path("C:\\Users\\a\\proj", "c:/users/a/proj/"));
        assert!(!same_path("C:/a/proj", "C:/a/proj2"));
    }

    #[test]
    fn only_direct_children_of_skills_roots_are_deleted() {
        let roots = vec![PathBuf::from("/p/.claude/skills"), PathBuf::from("/h/.claude/skills")];
        assert_eq!(folder_to_delete(Path::new("/h/.claude/skills/ask-me/SKILL.md"), &roots).unwrap(), PathBuf::from("/h/.claude/skills/ask-me"));
        assert!(folder_to_delete(Path::new("/h/.claude/plugins/x/skills/ask-me/SKILL.md"), &roots).is_err());
        assert!(folder_to_delete(Path::new("/p/.claude/skills/a/nested/SKILL.md"), &roots).is_err());
        assert!(folder_to_delete(Path::new("/p/.claude/skills/SKILL.md"), &roots).is_err());
    }

    #[test]
    fn groups_and_commands() {
        assert_eq!(group_of("personal", "bmad-agent-pm"), "bmad");
        assert_eq!(group_of("personal", "ask-me"), "personal");
        assert_eq!(group_of("project", "bmad-agent-pm"), "bmad");
        assert_eq!(group_of("project", "release"), "project");
        assert_eq!(command_of(Some("pixel-agents-app"), "ask-me"), "/pixel-agents-app:ask-me");
        assert_eq!(command_of(None, "release"), "/release");
    }
}
