//! 使用者自己養的一隻寵物（前端是 pet.js）：規則都是純函式（等級、進化、心情、每日上限、果實），
//! 存檔是小黑工作室資料夾裡的 pet.json（重裝、清瀏覽器資料都不會不見）。
//! 心情會隨時間慢慢下降，但最低就是「無精打采」，不會生病也不會死；一互動就回升。

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

const STATE_FILE: &str = "pet.json";
// 可以養的種類（造型在 pets.js 的 PETS，跟 agent 身邊的小怪獸同一套）
const SPECIES: [&str; 4] = ["coal", "jelly", "spark", "shroom"];
const MAX_NAME_CHARS: usize = 12;
const MAX_FRUITS: u32 = 99;
const MAX_MOOD: f64 = 100.0;
// 剛領養與「開心」的界線、「無精打采」的界線
const START_MOOD: f64 = 80.0;
const HAPPY_MOOD: f64 = 60.0;
const SAD_MOOD: f64 = 30.0;
// 沒互動時每小時掉多少心情
const MOOD_DECAY_PER_HOUR: f64 = 4.0;
const SECS_PER_HOUR: f64 = 3600.0;
// 每一級要的經驗：第 n 級升到 n+1 級要 XP_STEP × n
const XP_STEP: u32 = 20;
// 進化：幾級變成長期、完全體
const GROWN_LEVEL: u32 = 5;
const FINAL_LEVEL: u32 = 12;
// 配件與把戲：幾級解鎖
const ACCESSORIES: [(&str, &str, u32); 4] = [("hat", "帽子", 3), ("scarf", "圍巾", 6), ("glasses", "眼鏡", 9), ("crown", "皇冠", 15)];
const TRICKS: [(&str, &str, u32); 3] = [("spin", "轉圈", 4), ("roll", "翻滾", 8), ("dance", "跳舞", 13)];

/// 每個動作：給多少經驗、多少心情、每天最多從這個動作拿多少經驗（0＝不限）
#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    // agent 完成一輪工作：經驗＋果實
    AgentDone,
    // 使用者回答 agent 的問題或核准權限
    Answered,
    Pat,
    Feed,
    Play,
    Trick,
}

struct Reward {
    xp: u32,
    mood: f64,
    daily_xp_cap: u32,
}

const fn reward_of(action: Action) -> Reward {
    match action {
        Action::AgentDone => Reward { xp: 5, mood: 0.0, daily_xp_cap: 200 },
        Action::Answered => Reward { xp: 3, mood: 0.0, daily_xp_cap: 100 },
        Action::Pat => Reward { xp: 2, mood: 15.0, daily_xp_cap: 20 },
        Action::Feed => Reward { xp: 8, mood: 25.0, daily_xp_cap: 0 },
        Action::Play => Reward { xp: 6, mood: 30.0, daily_xp_cap: 30 },
        Action::Trick => Reward { xp: 0, mood: 10.0, daily_xp_cap: 0 },
    }
}

fn action_of(name: &str) -> Result<Action, String> {
    Ok(match name {
        "agentDone" => Action::AgentDone,
        "answered" => Action::Answered,
        "pat" => Action::Pat,
        "feed" => Action::Feed,
        "play" => Action::Play,
        "trick" => Action::Trick,
        _ => return Err(format!("不認得的動作：{name}")),
    })
}

/// 存檔的內容
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pet {
    species: String,
    name: String,
    xp: u32,
    fruits: u32,
    // 上次互動時的心情與時間（秒）；現在的心情用 mood_at 算
    mood: f64,
    mood_at: u64,
    equipped: Option<String>,
    // 今天（使用者當地日期）各動作已經拿了多少經驗
    day: String,
    daily_xp: std::collections::BTreeMap<String, u32>,
}

/// 領養：種類要是可以養的、名字去掉前後空白後 1～12 個字（純計算）
fn adopt(species: &str, name: &str, now: u64) -> Result<Pet, String> {
    if !SPECIES.contains(&species) {
        return Err(format!("沒有這種寵物：{species}"));
    }
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(format!("名字要 1～{MAX_NAME_CHARS} 個字"));
    }
    Ok(Pet { species: species.to_string(), name: name.to_string(), xp: 0, fruits: 3, mood: START_MOOD, mood_at: now, equipped: None, day: String::new(), daily_xp: Default::default() })
}

/// 現在的心情：上次的心情減掉經過的時間（純計算）
fn mood_at(pet: &Pet, now: u64) -> f64 {
    let hours = now.saturating_sub(pet.mood_at) as f64 / SECS_PER_HOUR;
    (pet.mood - hours * MOOD_DECAY_PER_HOUR).clamp(0.0, MAX_MOOD)
}

/// 經驗 → （等級, 這一級已經有的經驗, 升下一級要的經驗）（純計算）
fn level_of(xp: u32) -> (u32, u32, u32) {
    let mut level = 1;
    let mut rest = xp;
    while rest >= XP_STEP * level {
        rest -= XP_STEP * level;
        level += 1;
    }
    (level, rest, XP_STEP * level)
}

/// 進化階段：0 幼年、1 成長期、2 完全體（純計算）
fn stage_of(level: u32) -> u32 {
    if level >= FINAL_LEVEL {
        2
    } else if level >= GROWN_LEVEL {
        1
    } else {
        0
    }
}

fn unlocked(list: &[(&'static str, &'static str, u32)], level: u32) -> Vec<Value> {
    list.iter().map(|(id, label, at)| json!({ "id": id, "label": label, "level": at, "isUnlocked": level >= *at })).collect()
}

/// 做一個動作後的新狀態（純計算）；餵食沒有果實、把戲還沒解鎖就回錯誤
fn act(pet: &Pet, action: Action, now: u64, today: &str, trick: Option<&str>) -> Result<Pet, String> {
    let (level, _, _) = level_of(pet.xp);
    if action == Action::Feed && pet.fruits == 0 {
        return Err("沒有果實了：agent 每完成一輪工作會掉一顆".to_string());
    }
    if action == Action::Trick {
        let id = trick.ok_or("沒有指定把戲")?;
        let at = TRICKS.iter().find(|(trick_id, _, _)| *trick_id == id).map(|(_, _, at)| *at).ok_or_else(|| format!("沒有這個把戲：{id}"))?;
        if level < at {
            return Err(format!("{at} 級才學得會"));
        }
    }
    let reward = reward_of(action);
    let key = format!("{action:?}");
    // 換日了：每日上限重新計算
    let daily = if pet.day == today { pet.daily_xp.clone() } else { Default::default() };
    let used = daily.get(&key).copied().unwrap_or(0);
    let xp = if reward.daily_xp_cap == 0 { reward.xp } else { reward.xp.min(reward.daily_xp_cap.saturating_sub(used)) };
    let mut daily = daily;
    daily.insert(key, used + xp);
    // 使用者的互動才回升心情；agent 的工作不算（不然一直開著工作就永遠開心）
    let is_interaction = reward.mood > 0.0;
    let mood = if is_interaction { (mood_at(pet, now) + reward.mood).min(MAX_MOOD) } else { mood_at(pet, now) };
    let fruits = match action {
        Action::AgentDone => (pet.fruits + 1).min(MAX_FRUITS),
        Action::Feed => pet.fruits - 1,
        _ => pet.fruits,
    };
    Ok(Pet { xp: pet.xp + xp, fruits, mood, mood_at: now, day: today.to_string(), daily_xp: daily, ..pet.clone() })
}

/// 換配件：null＝拿掉；要已經解鎖（純計算）
fn equip(pet: &Pet, accessory: Option<&str>) -> Result<Pet, String> {
    let (level, _, _) = level_of(pet.xp);
    if let Some(id) = accessory {
        let at = ACCESSORIES.iter().find(|(item, _, _)| *item == id).map(|(_, _, at)| *at).ok_or_else(|| format!("沒有這個配件：{id}"))?;
        if level < at {
            return Err(format!("{at} 級才解鎖"));
        }
    }
    Ok(Pet { equipped: accessory.map(str::to_string), ..pet.clone() })
}

/// 給畫面的樣子（純計算）：等級、進化、心情、解鎖了什麼
fn view_of(pet: &Pet, now: u64) -> Value {
    let (level, into, need) = level_of(pet.xp);
    let mood = mood_at(pet, now);
    let mood_label = if mood >= HAPPY_MOOD { "開心" } else if mood >= SAD_MOOD { "普通" } else { "無精打采" };
    json!({
        "isAdopted": true,
        "species": pet.species,
        "name": pet.name,
        "level": level,
        "stage": stage_of(level),
        "xp": pet.xp,
        "xpIntoLevel": into,
        "xpForNext": need,
        "mood": mood.round(),
        "moodLabel": mood_label,
        "isSad": mood < SAD_MOOD,
        "fruits": pet.fruits,
        "equipped": pet.equipped,
        "accessories": unlocked(&ACCESSORIES, level),
        "tricks": unlocked(&TRICKS, level),
    })
}

// ---- 存檔（薄薄一層 I/O）----

fn state_path() -> Result<PathBuf, String> {
    crate::platform::app_dir().map(|dir| dir.join(STATE_FILE)).ok_or_else(|| "找不到小黑工作室的資料夾".to_string())
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn load() -> Result<Option<Pet>, String> {
    let path = state_path()?;
    let Ok(text) = std::fs::read_to_string(&path) else { return Ok(None) };
    serde_json::from_str(&text).map(Some).map_err(|e| format!("寵物存檔壞了（{}）：{e}", path.display()))
}

fn save(pet: &Pet) -> Result<(), String> {
    let path = state_path()?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(pet).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("存不了寵物：{e}"))
}

fn not_adopted() -> Value {
    json!({ "isAdopted": false, "species": SPECIES })
}

/// 寵物現在的樣子；還沒領養回 { isAdopted: false, species: [...] }
#[tauri::command]
pub async fn pet_state() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| Ok(load()?.map_or_else(not_adopted, |pet| view_of(&pet, now_secs())))).await.map_err(|e| e.to_string())?
}

/// 領養（已經有寵物就回錯誤）
#[tauri::command]
pub async fn pet_adopt(species: String, name: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if load()?.is_some() {
            return Err("已經有寵物了".to_string());
        }
        let now = now_secs();
        let pet = adopt(&species, &name, now)?;
        save(&pet)?;
        Ok(view_of(&pet, now))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 做一個動作（agentDone／answered／pat／feed／play／trick）；today 是使用者當地的日期（每日上限用）
#[tauri::command]
pub async fn pet_act(action: String, today: String, trick: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(pet) = load()? else { return Ok(not_adopted()) };
        let now = now_secs();
        let next = act(&pet, action_of(&action)?, now, &today, trick.as_deref())?;
        save(&next)?;
        Ok(view_of(&next, now))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 改名
#[tauri::command]
pub async fn pet_rename(name: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pet = load()?.ok_or("還沒有寵物")?;
        let renamed = adopt(&pet.species, &name, pet.mood_at).map(|fresh| Pet { name: fresh.name, ..pet })?;
        save(&renamed)?;
        Ok(view_of(&renamed, now_secs()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 換配件（null＝拿掉）
#[tauri::command]
pub async fn pet_equip(accessory: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pet = load()?.ok_or("還沒有寵物")?;
        let next = equip(&pet, accessory.as_deref())?;
        save(&next)?;
        Ok(view_of(&next, now_secs()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: &str = "2026-12-17";
    const HOUR: u64 = 3600;

    fn fresh() -> Pet {
        adopt("coal", "  小炭  ", 0).unwrap()
    }

    #[test]
    fn adopting_checks_species_and_name() {
        assert_eq!(fresh().name, "小炭");
        assert!(adopt("dragon", "龍", 0).is_err());
        assert!(adopt("coal", "   ", 0).is_err());
        assert!(adopt("coal", "一二三四五六七八九十一二三", 0).is_err());
    }

    #[test]
    fn levels_need_more_xp_each_time() {
        assert_eq!(level_of(0), (1, 0, 20));
        assert_eq!(level_of(20), (2, 0, 40));
        assert_eq!(level_of(59), (2, 39, 40));
        assert_eq!(level_of(60), (3, 0, 60));
    }

    #[test]
    fn evolution_stages_follow_level() {
        assert_eq!(stage_of(1), 0);
        assert_eq!(stage_of(GROWN_LEVEL), 1);
        assert_eq!(stage_of(FINAL_LEVEL), 2);
    }

    #[test]
    fn mood_drops_over_time_but_never_below_zero() {
        let pet = fresh();
        assert_eq!(mood_at(&pet, 0), START_MOOD);
        assert_eq!(mood_at(&pet, 5 * HOUR), START_MOOD - 20.0);
        assert_eq!(mood_at(&pet, 1000 * HOUR), 0.0);
    }

    #[test]
    fn patting_cheers_up_and_is_capped_per_day() {
        let sad = Pet { mood: 10.0, ..fresh() };
        let patted = act(&sad, Action::Pat, 0, DAY, None).unwrap();
        assert_eq!(patted.mood, 25.0);
        assert_eq!(patted.xp, 2);
        let many = (0..20).fold(fresh(), |pet, _| act(&pet, Action::Pat, 0, DAY, None).unwrap());
        assert_eq!(many.xp, 20);
        // 隔天又可以
        assert_eq!(act(&many, Action::Pat, 0, "2026-12-18", None).unwrap().xp, 22);
    }

    #[test]
    fn agent_work_gives_xp_and_fruit_but_not_mood() {
        let pet = fresh();
        let after = act(&pet, Action::AgentDone, 2 * HOUR, DAY, None).unwrap();
        assert_eq!((after.xp, after.fruits), (5, 4));
        assert_eq!(after.mood, START_MOOD - 8.0);
    }

    #[test]
    fn feeding_costs_a_fruit() {
        let hungry = Pet { fruits: 0, ..fresh() };
        assert!(act(&hungry, Action::Feed, 0, DAY, None).is_err());
        let fed = act(&fresh(), Action::Feed, 0, DAY, None).unwrap();
        assert_eq!((fed.fruits, fed.xp), (2, 8));
    }

    #[test]
    fn tricks_and_accessories_need_their_level() {
        let pet = fresh();
        assert!(act(&pet, Action::Trick, 0, DAY, Some("spin")).is_err());
        assert!(equip(&pet, Some("hat")).is_err());
        let grown = Pet { xp: 200, ..pet };
        assert!(act(&grown, Action::Trick, 0, DAY, Some("spin")).is_ok());
        assert_eq!(equip(&grown, Some("hat")).unwrap().equipped.as_deref(), Some("hat"));
        assert_eq!(equip(&grown, None).unwrap().equipped, None);
    }

    #[test]
    fn view_reports_sad_mood() {
        let view = view_of(&Pet { mood: 20.0, ..fresh() }, 0);
        assert_eq!(view["isSad"], true);
        assert_eq!(view["moodLabel"], "無精打采");
    }
}
