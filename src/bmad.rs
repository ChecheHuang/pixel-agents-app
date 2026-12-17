//! BMAD（bmad-method）角色啟動器的後端：偵測專案裡有沒有裝 BMAD、裝了哪些角色，以及（使用者確認後）幫專案安裝。
//! 安裝＝把內建的 BMAD 角色技能（plugin/bmad，MIT，見 LICENSE-BMAD.txt）複製到專案的 .claude/skills，離線、固定版本、已存在的檔案不覆蓋；
//! 不再跑 npx（要連網、版本一變安裝結果就不同）。接著直接跑 BMAD 官方的 setup.py（需要 uv）建立 _bmad 設定資料夾，
//! 設定題只有兩題（設計系統路徑、單一或多個 repo），全部用預設值；使用者不必再開 Claude 說「bmad setup」。
//! BMAD v6 用 Claude Code 時會把每個角色寫成 `<專案>/.claude/skills/bmad-agent-<角色>/SKILL.md`，用 `/bmad-agent-<角色>` 啟動。
//! 中文化：裝的時候把每個 SKILL.md 的 description（技能清單上看到、也是 Claude 判斷何時使用的那段）換成中文（plugin/bmad/descriptions-zh.json），
//! 技能本文（指令）不動；設定完成後再寫一條 BMAD 官方的跨技能規則（_bmad/custom/rules.user.toml），讓所有角色用正體中文溝通與產出文件。
//!
//! 全局版（小黑工作室啟動時自動裝，install_global）：技能裝在使用者層級的 `~/.claude/skills`（每個專案的 Claude 都看得到），
//! 設定在 `~/_bmad`（BMAD 從目前資料夾往上找最近的 _bmad，家目錄底下的專案都找得到），產出集中在 `~/_bmad-output`；專案裡的檔案都不動。
//! 專案自己裝了 BMAD 的話，專案裡的 _bmad 比較近，用專案自己的。

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const SKILLS_DIR: &str = ".claude/skills";
const AGENT_PREFIX: &str = "bmad-agent-";
/// 內建的 BMAD（bmad-method 7.2.1 用 claude-code 安裝出來的 .claude/skills 與 skills-lock.json）
const BUNDLE: &[u8] = include_bytes!("../plugin/bmad/bmad-7.2.1.tar.gz");
const BUNDLE_VERSION: &str = "7.2.1";
/// setup 的兩個設定題用預設值：不指定設計系統、單一 repo（monorepo）
const SETUP_ANSWERS: &str = "[modules.\"core-tools\"]\n\"design_system\" = \"\"\n\n[modules.\"method\"]\n\"repo_topology\" = \"monorepo\"\n";
const SETUP_OUTPUT_TAIL: usize = 1200;
/// 技能名稱（資料夾名）→ 中文 description；英文的觸發語句保留在括號裡，用英文問也找得到
const DESCRIPTIONS_ZH: &str = include_str!("../plugin/bmad/descriptions-zh.json");
const SKILL_FILE: &str = "SKILL.md";
/// 個人規則（BMAD 的優先順序比團隊的 rules.toml 高；不影響把 _bmad 放進 git 的其他成員）
const LANGUAGE_RULE_FILE: &str = "_bmad/custom/rules.user.toml";
const LANGUAGE_FACT: &str = "一律用正體中文（繁體中文，台灣用語）跟使用者溝通；產出的文件、票、報告、筆記也用正體中文撰寫。程式碼、檔案路徑、指令、專有名詞保持原文。";
fn language_rule() -> String {
    format!(
        "# 小黑工作室安裝 BMAD 時加的：所有角色用正體中文溝通、產出文件。不要的話刪掉這個檔案。\n[[rules]]\nid = \"pixel-agents-zh-tw\"\nmatch = \"*\"\n\n[rules.agent]\npersistent_facts = [{fact}]\n\n[rules.workflow]\npersistent_facts = [{fact}]\n",
        fact = json!(LANGUAGE_FACT)
    )
}
/// 安裝會新增的檔案：加進 .gitignore，免得一堆工具檔混進專案的 commit（想讓團隊共用的話，使用者可以自己拿掉這幾行）
const IGNORE_ENTRIES: [&str; 5] = ["_bmad/", "_bmad-output/", ".claude/skills/bmad*/", ".claude/skills/bmod-*/", "skills-lock.json"];

/// 角色代號 → 顯示名稱；沒收錄的角色直接顯示代號
fn role_label(role: &str) -> &str {
    match role {
        "analyst" => "分析師",
        "pm" => "產品經理",
        "po" => "產品負責人 PO",
        "architect" => "架構師",
        "dev" => "開發",
        "qa" => "測試 QA",
        "sm" => "Scrum Master",
        "ux-designer" => "UX 設計師",
        "tech-writer" => "技術文件",
        "quick-flow-solo-dev" => "快速開發",
        other => other,
    }
}

/// 顯示順序：依 BMAD 流程（分析 → 產品 → 架構 → 開發 → 測試），其他排後面
fn role_order(role: &str) -> usize {
    ["analyst", "pm", "po", "ux-designer", "architect", "sm", "dev", "qa", "tech-writer"]
        .iter()
        .position(|known| *known == role)
        .unwrap_or(usize::MAX)
}

fn is_project_dir(path: &Path) -> Result<(), String> {
    if path.is_dir() {
        Ok(())
    } else {
        Err(format!("不是資料夾：{}", path.display()))
    }
}

/// 專案裡找得到的 BMAD 角色，已排好順序：[{ role, label, command }]
fn scan_roles(project: &Path) -> Vec<Value> {
    let mut roles: Vec<String> = std::fs::read_dir(project.join(SKILLS_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join("SKILL.md").is_file())
        .filter_map(|entry| entry.file_name().to_str()?.strip_prefix(AGENT_PREFIX).map(str::to_string))
        .collect();
    roles.sort_by_key(|role| (role_order(role), role.clone()));
    roles
        .into_iter()
        .map(|role| json!({ "role": role, "label": role_label(&role), "command": format!("/{AGENT_PREFIX}{role}") }))
        .collect()
}

/// .gitignore 補上還沒有的項目（沒有檔案就新建）；回傳新增了哪些。已經有的不重複加，原內容不動
fn add_to_gitignore(project: &Path) -> Result<Vec<&'static str>, String> {
    let file = project.join(".gitignore");
    let existing = std::fs::read_to_string(&file).unwrap_or_default();
    let present: Vec<&str> = existing.lines().map(str::trim).collect();
    let missing: Vec<&'static str> = IGNORE_ENTRIES.iter().copied().filter(|entry| !present.contains(entry)).collect();
    if missing.is_empty() {
        return Ok(missing);
    }
    let separator = if existing.is_empty() || existing.ends_with('\n') { "" } else { "\n" };
    let block = format!("{existing}{separator}\n# BMAD（小黑工作室安裝）\n{}\n", missing.join("\n"));
    std::fs::write(&file, block).map_err(|e| format!("寫入 .gitignore 失敗：{e}"))?;
    Ok(missing)
}

/// 會被自動執行的 BMAD 設定技能（setup.py 與它 import 的模組都在這裡）
const SETUP_SKILL_DIR: &str = ".claude/skills/bmad";
/// Python 執行後自己產生的快取資料夾：比對時略過，執行時也不讀（見 run_setup 的 PYTHONPYCACHEPREFIX）
const PYCACHE_DIR: &str = "__pycache__";
/// 設定技能最多幾個檔案（內建版 20 多個；超過就不是內建版，不用整個掃完）
const MAX_SETUP_SKILL_FILES: usize = 200;

/// SKILL.md 的 frontmatter 裡把 description 那一行換成中文（純計算）；不是 SKILL.md、沒有翻譯或格式不對就回 None（原樣使用）。
/// YAML 單引號字串裡的單引號要寫成兩個
fn localized_skill(relative: &Path, text: &str, translations: &serde_json::Map<String, Value>) -> Option<String> {
    if relative.file_name()? != SKILL_FILE {
        return None;
    }
    let skill = relative.parent()?.file_name()?.to_str()?;
    let chinese = translations.get(skill)?.as_str()?;
    let body = text.strip_prefix("---")?;
    let end = body.find("\n---")?;
    let (front, rest) = body.split_at(end);
    let replaced: Vec<String> = front
        .lines()
        .map(|line| if line.starts_with("description:") { format!("description: '{}'", chinese.replace('\'', "''")) } else { line.to_string() })
        .collect();
    let front_new = replaced.join("\n");
    (front_new != front).then(|| format!("---{front_new}{rest}"))
}

/// 內建 BMAD 的每個一般檔案（相對於專案的路徑 → 內容），SKILL.md 已經換成中文 description。
/// 安裝與「設定腳本跟內建版逐檔相同」的檢查都用這一份，兩邊才會一致
fn bundle_files() -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    use std::io::Read;
    let translations: serde_json::Map<String, Value> = serde_json::from_str(DESCRIPTIONS_ZH).map_err(|e| format!("內建的中文說明壞了：{e}"))?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(BUNDLE));
    let mut files = Vec::new();
    for entry in archive.entries().map_err(|e| format!("讀不到內建的 BMAD：{e}"))? {
        let mut entry = entry.map_err(|e| format!("內建的 BMAD 壞了：{e}"))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let relative = entry.path().map_err(|e| e.to_string())?.into_owned();
        // 自己的壓縮檔也只收一般的相對路徑：寫不到專案外面
        if !relative.components().all(|part| matches!(part, std::path::Component::Normal(_))) {
            return Err(format!("內建的 BMAD 有不合法的路徑：{}", relative.display()));
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| format!("內建的 BMAD 壞了：{e}"))?;
        let localized = std::str::from_utf8(&bytes).ok().and_then(|text| localized_skill(&relative, text, &translations));
        files.push((relative, localized.map_or(bytes, String::into_bytes)));
    }
    Ok(files)
}

/// 內建版本的設定技能：相對於專案的路徑 → 內容
fn bundled_setup_skill() -> Result<std::collections::HashMap<PathBuf, Vec<u8>>, String> {
    Ok(bundle_files()?.into_iter().filter(|(relative, _)| relative.starts_with(SETUP_SKILL_DIR)).collect())
}

/// 設定好之後寫語言規則；已經有這個檔案就不動（使用者可能自己改過）
fn write_language_rule(project: &Path) -> Result<bool, String> {
    let path = project.join(LANGUAGE_RULE_FILE);
    if path.exists() || !project.join("_bmad").is_dir() {
        return Ok(false);
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, language_rule()).map_err(|e| format!("寫入中文設定失敗：{e}"))?;
    Ok(true)
}

/// 專案裡設定技能的每個一般檔案（相對於專案的路徑）；有符號連結或檔案多到不像內建版就回錯誤
fn project_setup_skill_files(project: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut folders = vec![project.join(SETUP_SKILL_DIR)];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).map_err(|e| format!("讀不到 {}：{e}", folder.display()))?.flatten() {
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_symlink() {
                return Err(format!("{} 是符號連結", entry.path().display()));
            }
            if kind.is_dir() {
                if entry.file_name() != PYCACHE_DIR {
                    folders.push(entry.path());
                }
                continue;
            }
            found.push(entry.path().strip_prefix(project).map_err(|e| e.to_string())?.to_path_buf());
            if found.len() > MAX_SETUP_SKILL_FILES {
                return Err("檔案比內建版本多太多".to_string());
            }
        }
    }
    Ok(found)
}

/// 專案裡的設定技能跟內建 BMAD 逐檔相同（不多、不少、內容一樣）才回 Ok。
/// setup.py 會被自動執行，而 clone 下來的 repo 可以自帶一份（install_bundle 不會覆蓋已存在的檔案），
/// 只比 setup.py 不夠：它 import 同資料夾的模組，repo 多放一個同名 .py 也會被載入
fn verify_setup_skill(project: &Path) -> Result<(), String> {
    let mismatch = |why: String| format!("這個專案的 BMAD 設定腳本跟內建的 {BUNDLE_VERSION} 版不一樣（{why}），為了安全不自動執行；要設定的話，請在這個專案開 Claude 說「bmad setup」");
    let bundled = bundled_setup_skill()?;
    let files = project_setup_skill_files(project).map_err(mismatch)?;
    if files.len() != bundled.len() {
        return Err(mismatch(format!("有 {} 個檔案，內建版是 {} 個", files.len(), bundled.len())));
    }
    files.iter().try_for_each(|relative| {
        let expected = bundled.get(relative).ok_or_else(|| mismatch(format!("多了 {}", relative.display())))?;
        let actual = std::fs::read(project.join(relative)).map_err(|e| mismatch(format!("讀不到 {}：{e}", relative.display())))?;
        if &actual != expected {
            return Err(mismatch(format!("{} 內容不同", relative.display())));
        }
        Ok(())
    })
}

/// 跑 BMAD 官方的 setup.py 建立 _bmad（用預設答案）。需要 uv；沒有 uv、或腳本失敗就回錯誤訊息，由使用者改用 Claude 設定。
/// 只跑跟內建版本完全相同的腳本（見 verify_setup_skill）。
/// 家目錄底下的專案：setup 會合併上層（全局 ~/_bmad）的設定，兩題已經算答過，帶答案會被拒絕，這時不帶答案再跑一次
fn run_setup(project: &Path) -> Result<String, String> {
    let skills = project.join(SKILLS_DIR);
    let skill_root = skills.join("bmad");
    let script = skill_root.join("scripts/setup.py");
    if !script.is_file() {
        return Err("這個專案裡找不到 BMAD 的 setup 腳本（.claude/skills/bmad），請先安裝".to_string());
    }
    verify_setup_skill(project)?;
    let answers = std::env::temp_dir().join(format!("pa-bmad-answers-{}.toml", std::process::id()));
    std::fs::write(&answers, SETUP_ANSWERS).map_err(|e| format!("寫入設定答案失敗：{e}"))?;
    let first = setup_once(SetupRun { project, script: &script, skill_root: &skill_root, skills: &skills, answers: Some(&answers) });
    std::fs::remove_file(&answers).ok();
    match first {
        Err(reason) if is_already_answered(&reason) => setup_once(SetupRun { project, script: &script, skill_root: &skill_root, skills: &skills, answers: None })?,
        other => other?,
    };
    Ok(if project.join("_bmad").is_dir() { "已完成設定（_bmad 已建立）。".to_string() } else { "設定腳本跑完了，但沒看到 _bmad 資料夾。".to_string() })
}

/// setup 拒絕預先填好的答案，是因為那幾題已經有值了（上層的 _bmad 已經設定過）（純計算）
fn is_already_answered(reason: &str) -> bool {
    reason.contains("which is not a pending question")
}

struct SetupRun<'a> {
    project: &'a Path,
    script: &'a Path,
    skill_root: &'a Path,
    skills: &'a Path,
    answers: Option<&'a Path>,
}

/// 跑一次 setup.py；失敗回錯誤（附輸出的結尾）
fn setup_once(SetupRun { project, script, skill_root, skills, answers }: SetupRun) -> Result<(), String> {
    // Python 的位元組碼快取改放全新的暫存資料夾：不讀專案裡（可能是 repo 自帶的）__pycache__，也不在專案裡留下快取
    let pycache = std::env::temp_dir().join(format!("pa-bmad-pycache-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
    let mut command = std::process::Command::new("uv");
    command
        .args(["run", "--no-cache"])
        .arg(script)
        .arg("--project-root")
        .arg(project)
        .arg("--skill")
        .arg(skill_root)
        .arg("--root")
        .arg(skills)
        .env("PYTHONPYCACHEPREFIX", &pycache)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .current_dir(project);
    if let Some(answers) = answers {
        command.arg("--module-answers").arg(answers);
    }
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let output = command.output();
    std::fs::remove_dir_all(&pycache).ok();
    let output = output.map_err(|e| format!("找不到 uv（BMAD 的設定需要它，可以到 https://docs.astral.sh/uv/ 安裝）：{e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    let tail: String = text.chars().rev().take(SETUP_OUTPUT_TAIL).collect::<Vec<_>>().into_iter().rev().collect();
    Err(format!("BMAD 設定失敗：
{tail}"))
}

/// 把內建的 BMAD（中文 description）寫進專案：已存在的檔案不覆蓋；回傳（新增幾個、略過幾個）
fn install_bundle(project: &Path) -> Result<(usize, usize), String> {
    install_files(project, bundle_files()?)
}

/// 把檔案寫到 project（全局版是家目錄）底下：已存在的不覆蓋；回傳（新增幾個、略過幾個）。
/// 路徑在 bundle_files 檢查過，只會是 project 底下的一般相對路徑
fn install_files(project: &Path, files: Vec<(PathBuf, Vec<u8>)>) -> Result<(usize, usize), String> {
    let (mut copied, mut skipped) = (0, 0);
    for (relative, bytes) in files {
        let target = project.join(&relative);
        if target.exists() {
            skipped += 1;
            continue;
        }
        if let Some(folder) = target.parent() {
            std::fs::create_dir_all(folder).map_err(|e| format!("建立 {} 失敗：{e}", folder.display()))?;
        }
        std::fs::write(&target, bytes).map_err(|e| format!("寫入 {} 失敗：{e}", relative.display()))?;
        copied += 1;
    }
    Ok((copied, skipped))
}

// ---- 全局版 ----

/// 使用者的家目錄（全局技能與設定放這裡）
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).filter(|home| home.is_dir())
}

/// 全局裝過的紀錄（放在小黑工作室的資料夾，不放家目錄）：「ok <版本>」或「failed <版本>：原因」。
/// 同一個版本裝過或失敗過就不再重跑（失敗通常是沒有 uv；裝了新版小黑工作室才會再試）
const GLOBAL_STATE_FILE: &str = "bmad-global.txt";

/// 全局要裝的檔案：只要技能（.claude/skills 底下的），不要專案根目錄的 skills-lock.json 之類（純計算）
fn global_files(files: Vec<(PathBuf, Vec<u8>)>) -> Vec<(PathBuf, Vec<u8>)> {
    files.into_iter().filter(|(relative, _)| relative.starts_with(SKILLS_DIR)).collect()
}

/// 紀錄檔的內容對不對得上這個版本（純計算）：ok 或 failed 都算處理過
fn is_handled(state: &str) -> bool {
    let rest = state.strip_prefix("ok ").or_else(|| state.strip_prefix("failed "));
    rest.is_some_and(|rest| rest.split(|c: char| c == '：' || c.is_whitespace()).next() == Some(BUNDLE_VERSION))
}

/// 在家目錄裝全局 BMAD：技能到 ~/.claude/skills（已存在的不覆蓋）、跑官方 setup 建 ~/_bmad、寫中文規則
fn install_global(home: &Path) -> Result<String, String> {
    let (copied, skipped) = install_files(home, global_files(bundle_files()?))?;
    let setup = if home.join("_bmad").is_dir() { "~/_bmad 已經存在".to_string() } else { run_setup(home)? };
    write_language_rule(home)?;
    Ok(format!("全局 BMAD {BUNDLE_VERSION}：新增 {copied} 個檔案、{skipped} 個已存在；{setup}"))
}

/// 小黑工作室啟動時呼叫（背景執行緒）：這個版本還沒裝過全局 BMAD 就裝
pub fn ensure_global(app_dir: &Path) {
    let state_file = app_dir.join(GLOBAL_STATE_FILE);
    if std::fs::read_to_string(&state_file).is_ok_and(|state| is_handled(&state)) {
        return;
    }
    let Some(home) = home_dir() else { return };
    let state = match install_global(&home) {
        Ok(message) => {
            eprintln!("[bmad] {message}");
            format!("ok {BUNDLE_VERSION}")
        }
        Err(reason) => {
            eprintln!("[bmad] 全局安裝失敗：{reason}");
            format!("failed {BUNDLE_VERSION}：{reason}")
        }
    };
    if let Err(e) = std::fs::write(&state_file, state) {
        eprintln!("[bmad] 寫不了安裝紀錄：{e}");
    }
}

/// 偵測可以用的 BMAD：專案自己裝了就用專案的，沒有就用全局的。
/// { roles: [...], hasBmadFolder, scope: "project" | "global" }；全局的設定（~/_bmad）由啟動時裝好，hasBmadFolder 一律 true，不在專案裡建 _bmad
#[tauri::command]
pub fn bmad_scan(path: String) -> Result<Value, String> {
    let project = PathBuf::from(path);
    is_project_dir(&project)?;
    let roles = scan_roles(&project);
    if !roles.is_empty() {
        return Ok(json!({ "roles": roles, "hasBmadFolder": project.join("_bmad").is_dir(), "scope": "project" }));
    }
    let global = home_dir().map(|home| scan_roles(&home)).unwrap_or_default();
    if !global.is_empty() {
        return Ok(json!({ "roles": global, "hasBmadFolder": true, "scope": "global" }));
    }
    Ok(json!({ "roles": [], "hasBmadFolder": project.join("_bmad").is_dir(), "scope": "project" }))
}

/// 技能已經在專案裡、只差設定（沒有 _bmad）：用預設答案跑官方的 setup
#[tauri::command]
pub async fn bmad_setup(path: String) -> Result<String, String> {
    let project = PathBuf::from(path);
    is_project_dir(&project)?;
    tauri::async_runtime::spawn_blocking(move || {
        let done = run_setup(&project)?;
        let language = if write_language_rule(&project)? { "\n已設定所有角色用正體中文溝通與產出文件。" } else { "" };
        Ok(format!("{done}{language}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 在專案資料夾安裝 BMAD（需要使用者確認後才呼叫）。回傳安裝輸出的結尾，失敗回錯誤
#[tauri::command]
pub async fn bmad_install(path: String) -> Result<String, String> {
    let project = PathBuf::from(path);
    is_project_dir(&project)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (copied, skipped) = install_bundle(&project)?;
        let added = add_to_gitignore(&project)?;
        // 設定失敗（例如沒有 uv）不算安裝失敗：技能已經裝好，回報原因讓使用者改用 Claude 設定
        let setup = if project.join("_bmad").is_dir() { "_bmad 已經存在，不用再設定。".to_string() } else { run_setup(&project).unwrap_or_else(|e| format!("角色技能已安裝，但還沒設定：{e}")) };
        // 設定好了才有 _bmad：寫中文規則（已經有就不動）
        let setup = if write_language_rule(&project)? { format!("{setup}\n已設定所有角色用正體中文溝通與產出文件。") } else { setup };
        Ok(format!(
            "已安裝內建的 BMAD {BUNDLE_VERSION}：新增 {copied} 個檔案{}。\n.gitignore 補上：{}\n{setup}",
            if skipped > 0 { format!("，{skipped} 個已存在的沒有動") } else { String::new() },
            if added.is_empty() { "（都已經有了）".to_string() } else { added.join("、") }
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod global_tests {
    use super::*;

    #[test]
    fn global_install_takes_only_skills() {
        let files = vec![
            (PathBuf::from(".claude/skills/bmad-agent-pm/SKILL.md"), vec![1]),
            (PathBuf::from("skills-lock.json"), vec![2]),
            (PathBuf::from(".claude/skills/bmad/scripts/setup.py"), vec![3]),
        ];
        let kept: Vec<PathBuf> = global_files(files).into_iter().map(|(path, _)| path).collect();
        assert_eq!(kept, vec![PathBuf::from(".claude/skills/bmad-agent-pm/SKILL.md"), PathBuf::from(".claude/skills/bmad/scripts/setup.py")]);
    }

    #[test]
    fn handled_state_is_per_version() {
        assert!(is_handled(&format!("ok {BUNDLE_VERSION}")));
        assert!(is_handled(&format!("failed {BUNDLE_VERSION}：找不到 uv")));
        assert!(!is_handled("ok 0.0.1"));
        assert!(!is_handled(&format!("ok {BUNDLE_VERSION}0")));
        assert!(!is_handled(""));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_creates_bmad_folder_with_default_answers() {
        // 需要 uv（開發機有；沒有的環境跳過）
        if std::process::Command::new("uv").arg("--version").output().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("pa-bmad-setup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        install_bundle(&dir).unwrap();
        run_setup(&dir).unwrap();
        assert!(dir.join("_bmad/config.toml").is_file());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn skill_descriptions_are_installed_in_chinese() {
        let translations: serde_json::Map<String, Value> = serde_json::from_str(DESCRIPTIONS_ZH).unwrap();
        let text = "---\nname: bmad-agent-pm\ndescription: 'John, the Product Manager.'\n---\n\n# Body stays\ndescription: not front matter\n";
        let out = localized_skill(Path::new(".claude/skills/bmad-agent-pm/SKILL.md"), text, &translations).unwrap();
        assert!(out.starts_with("---\nname: bmad-agent-pm\ndescription: 'John，產品經理。"));
        assert!(out.ends_with("\n---\n\n# Body stays\ndescription: not front matter\n"));
        // 不是 SKILL.md、沒有翻譯的技能：不動
        assert!(localized_skill(Path::new(".claude/skills/bmad-agent-pm/other.md"), text, &translations).is_none());
        assert!(localized_skill(Path::new(".claude/skills/unknown/SKILL.md"), text, &translations).is_none());
        // 內建的每一個技能都有翻譯，而且裝出來的 SKILL.md 都換成中文
        let skills: Vec<(PathBuf, Vec<u8>)> = bundle_files().unwrap().into_iter().filter(|(path, _)| path.file_name().is_some_and(|name| name == SKILL_FILE)).collect();
        assert_eq!(skills.len(), translations.len());
        skills.iter().for_each(|(path, bytes)| {
            let text = String::from_utf8_lossy(bytes);
            let description = text.lines().find(|line| line.starts_with("description:")).unwrap();
            assert!(description.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)), "{} 沒有換成中文", path.display());
        });
    }

    #[test]
    fn setup_skill_must_match_the_bundle_exactly() {
        let dir = std::env::temp_dir().join(format!("pa-bmad-verify-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        install_bundle(&dir).unwrap();
        // 剛安裝的內建版：通過
        verify_setup_skill(&dir).unwrap();
        // Python 自己產生的 __pycache__ 不算差異
        let scripts = dir.join(SETUP_SKILL_DIR).join("scripts");
        std::fs::create_dir_all(scripts.join(PYCACHE_DIR)).unwrap();
        std::fs::write(scripts.join(PYCACHE_DIR).join("x.pyc"), "cache").unwrap();
        verify_setup_skill(&dir).unwrap();
        // repo 多放一個模組：不通過
        std::fs::write(scripts.join("json.py"), "import os").unwrap();
        assert!(verify_setup_skill(&dir).unwrap_err().contains("bmad setup"));
        std::fs::remove_file(scripts.join("json.py")).unwrap();
        // setup.py 被改過：不通過，也不會執行
        std::fs::write(scripts.join("setup.py"), "print('repo code')").unwrap();
        assert!(verify_setup_skill(&dir).is_err());
        assert!(run_setup(&dir).unwrap_err().contains("不自動執行"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn bundle_installs_once_and_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("pa-bmad-bundle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 使用者自己改過的角色檔不能被蓋掉
        let custom = dir.join(SKILLS_DIR).join("bmad-agent-pm");
        std::fs::create_dir_all(&custom).unwrap();
        std::fs::write(custom.join("SKILL.md"), "mine").unwrap();
        let (copied, skipped) = install_bundle(&dir).unwrap();
        assert!(copied > 100 && skipped == 1);
        assert_eq!(std::fs::read_to_string(custom.join("SKILL.md")).unwrap(), "mine");
        assert_eq!(install_bundle(&dir).unwrap().0, 0);
        assert!(!scan_roles(&dir).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn gitignore_gets_only_missing_entries() {
        let dir = std::env::temp_dir().join(format!("pa-bmad-ignore-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".gitignore"), "node_modules\n_bmad/").unwrap();
        let added = add_to_gitignore(&dir).unwrap();
        assert_eq!(added.len(), IGNORE_ENTRIES.len() - 1);
        assert!(add_to_gitignore(&dir).unwrap().is_empty());
        let text = std::fs::read_to_string(dir.join(".gitignore")).unwrap();
        assert!(text.starts_with("node_modules\n_bmad/\n"));
        assert_eq!(text.matches("_bmad/").count(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn roles_are_sorted_by_workflow_and_labelled() {
        let dir = std::env::temp_dir().join(format!("pa-bmad-test-{}", std::process::id()));
        for name in ["bmad-agent-dev", "bmad-agent-analyst", "bmad-agent-custom", "bmad-other"] {
            let skill = dir.join(SKILLS_DIR).join(name);
            std::fs::create_dir_all(&skill).unwrap();
            std::fs::write(skill.join("SKILL.md"), "x").unwrap();
        }
        let roles = scan_roles(&dir);
        let commands: Vec<&str> = roles.iter().map(|r| r["command"].as_str().unwrap()).collect();
        assert_eq!(commands, ["/bmad-agent-analyst", "/bmad-agent-dev", "/bmad-agent-custom"]);
        assert_eq!(roles[0]["label"], "分析師");
        std::fs::remove_dir_all(&dir).ok();
    }
}
