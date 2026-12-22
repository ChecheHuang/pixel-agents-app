//! 即時天氣（前端是 weather-live.js）：Windows 定位服務拿目前位置、Open-Meteo 查天氣與搜尋城市，
//! 把天氣代碼換成終端機背景的天氣特效（terminal-weather.js）與密度。
//! 隱私：座標只留到小數第一位（約 10 公里）再送出；查天氣只送座標，不送其他資料。
//! 即時天氣的排程與快取也在這裡（weather_live_watch）：每 30 分鐘查一次、結果存檔，變了才通知頁面；頁面只負責畫。

use crate::page_notice::PageNotice;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Condvar, Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const FORECAST_URL: &str = "https://api.open-meteo.com/v1/forecast";
const GEOCODING_URL: &str = "https://geocoding-api.open-meteo.com/v1/search";
const SEARCH_LIMIT: &str = "5";
// 座標留幾位小數：0.1 度約 10 公里，查天氣夠用，又不送出精確位置
const COARSE_SCALE: f64 = 10.0;

/// 座標四捨五入到小數第一位（純計算）
fn coarse(value: f64) -> f64 {
    (value * COARSE_SCALE).round() / COARSE_SCALE
}

/// 終端機背景要畫的樣子：特效（terminal-weather.js 的 id，"none"＝不畫）、密度倍數、中文說明
#[derive(Debug, PartialEq)]
struct Look {
    effect: &'static str,
    intensity: f64,
    label: &'static str,
}

const fn look(effect: &'static str, intensity: f64, label: &'static str) -> Look {
    Look { effect, intensity, label }
}

/// WMO 天氣代碼（Open-Meteo 的 weather_code）→ 特效（純計算）。晴天的晚上畫星星與流星，白天不畫
fn look_of(code: u64, is_day: bool) -> Look {
    match code {
        0 if is_day => look("none", 1.0, "晴"),
        1 if is_day => look("none", 1.0, "晴時多雲"),
        0 | 1 => look("meteor", 1.0, "晴朗的夜晚"),
        2 => look("clouds", 0.6, "多雲"),
        3 => look("clouds", 1.2, "陰天"),
        45 | 48 => look("fog", 1.0, "霧"),
        51 => look("rain", 0.3, "毛毛雨"),
        53 => look("rain", 0.45, "毛毛雨"),
        55 => look("rain", 0.6, "毛毛雨"),
        56 | 57 => look("rain", 0.5, "凍毛毛雨"),
        61 => look("rain", 0.6, "小雨"),
        63 => look("rain", 1.0, "中雨"),
        65 => look("rain", 1.6, "大雨"),
        66 | 67 => look("rain", 1.0, "凍雨"),
        71 => look("snow", 0.6, "小雪"),
        73 => look("snow", 1.0, "中雪"),
        75 => look("snow", 1.6, "大雪"),
        77 => look("snow", 0.5, "霰"),
        80 => look("rain", 0.7, "陣雨"),
        81 => look("rain", 1.1, "較大的陣雨"),
        82 => look("rain", 1.7, "豪雨"),
        85 => look("snow", 0.8, "陣雪"),
        86 => look("snow", 1.5, "大陣雪"),
        95 => look("storm", 1.0, "雷雨"),
        96 | 99 => look("storm", 1.4, "雷雨夾冰雹"),
        _ => look("none", 1.0, "天氣不明"),
    }
}

fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
    ureq::Agent::config_builder().tls_config(tls).timeout_global(Some(REQUEST_TIMEOUT)).build().into()
}

fn get_json(request: ureq::RequestBuilder<ureq::typestate::WithoutBody>) -> Result<Value, String> {
    let body = request
        .call()
        .map_err(|e| format!("連不上天氣服務：{e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("讀不到天氣服務的回應：{e}"))?;
    serde_json::from_str(&body).map_err(|e| format!("天氣服務回傳的資料看不懂：{e}"))
}

/// Open-Meteo 的 current 區塊 → 給前端的天氣（純計算）
fn weather_of(current: &Value) -> Result<Value, String> {
    let code = current["weather_code"].as_u64().ok_or("天氣服務沒有回傳天氣代碼")?;
    let is_day = current["is_day"].as_u64().unwrap_or(1) == 1;
    let Look { effect, intensity, label } = look_of(code, is_day);
    Ok(json!({ "code": code, "isDay": is_day, "temp": current["temperature_2m"].as_f64(), "effect": effect, "intensity": intensity, "label": label }))
}

fn fetch_weather(Coordinates { lat, lon }: Coordinates) -> Result<Value, String> {
    let request = agent()
        .get(FORECAST_URL)
        .query("latitude", coarse(lat).to_string())
        .query("longitude", coarse(lon).to_string())
        .query("current", "weather_code,temperature_2m,is_day")
        .query("timezone", "auto");
    weather_of(&get_json(request)?["current"])
}

#[derive(Clone, Copy)]
struct Coordinates {
    lat: f64,
    lon: f64,
}

/// 查這個位置現在的天氣：{ code, isDay, temp, effect, intensity, label }
#[tauri::command]
pub async fn weather_fetch(lat: f64, lon: f64) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || fetch_weather(Coordinates { lat, lon })).await.map_err(|e| e.to_string())?
}

const MAX_RESULTS: usize = 5;

/// 搜尋城市要試的寫法（純計算）：Open-Meteo 的中文地名不齊（例如「台北市」找得到、「台北」找不到），
/// 所以也試加「市」、「台／臺」互換；英文或已經有「市」的照原樣
fn name_variants(name: &str) -> Vec<String> {
    let name = name.trim();
    let with_city = if name.ends_with('市') || name.is_ascii() { None } else { Some(format!("{name}市")) };
    let swapped = [name.replace('臺', "台"), name.replace('台', "臺")];
    let mut variants: Vec<String> = std::iter::once(name.to_string()).chain(with_city.clone()).chain(swapped.iter().cloned()).chain(swapped.iter().filter_map(|other| with_city.as_ref().map(|_| format!("{other}市")))).collect();
    let mut seen = std::collections::HashSet::new();
    variants.retain(|variant| !variant.is_empty() && seen.insert(variant.clone()));
    variants
}

fn search_once(name: &str) -> Result<Vec<Value>, String> {
    let request = agent().get(GEOCODING_URL).query("name", name).query("count", SEARCH_LIMIT).query("language", "zh").query("format", "json");
    let found = get_json(request)?;
    Ok(found["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|place| {
            let region = [place["admin1"].as_str(), place["country"].as_str()].into_iter().flatten().collect::<Vec<_>>().join("、");
            Some(json!({ "name": place["name"].as_str()?, "region": region, "lat": coarse(place["latitude"].as_f64()?), "lon": coarse(place["longitude"].as_f64()?) }))
        })
        .collect())
}

/// 用名稱搜尋城市（手動選位置用）：[{ name, region, lat, lon }]，幾種寫法的結果合併、同一個位置只留一個
#[tauri::command]
pub async fn weather_search(name: String) -> Result<Vec<Value>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut seen = std::collections::HashSet::new();
        let mut found = Vec::new();
        for variant in name_variants(&name) {
            for place in search_once(&variant)? {
                if seen.insert(place["lat"].to_string() + &place["lon"].to_string()) {
                    found.push(place);
                }
            }
            if found.len() >= MAX_RESULTS {
                break;
            }
        }
        found.truncate(MAX_RESULTS);
        Ok(found)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 用 Windows 定位服務拿目前位置（已經四捨五入）：{ lat, lon }。沒開位置權限就回錯誤，前端改請使用者選城市
#[tauri::command]
pub async fn weather_locate() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(locate).await.map_err(|e| e.to_string())?
}

// ---- 即時天氣：排程與快取 ----
// 只有頁面真的要即時天氣（有 session 選了「📍 即時天氣」，weather-live.js 的 ensure）才開始；之後頁面看不看得到都照排程查，
// 30 分鐘一次只是一個小請求，換來頁面暫停時不必靠頁面的計時器。

const LIVE_REFRESH_MS: u64 = 30 * 60 * 1000;
/// 查不到（沒網路、沒權限）時，過幾分鐘再試
const LIVE_RETRY_MS: u64 = 5 * 60 * 1000;
/// 執行緒最多睡多久就醒來對一次時鐘：電腦睡眠時單調時鐘不走，只靠一次睡 30 分鐘，醒來後天氣會舊上好一陣子
const LIVE_MAX_SLEEP_MS: u64 = 60 * 1000;
const LIVE_CACHE_FILE: &str = "live-weather.json";
const GPS_NAME: &str = "目前位置";

/// 使用者選的城市（weather-live.js 記在 localStorage，會跟著設定匯出）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct City {
    name: String,
    lat: f64,
    lon: f64,
}

/// 要查哪裡：選了城市就是城市，None＝用 Windows 定位
type Source = Option<City>;

struct Live {
    wanted: Source,
    /// 上次查的是哪裡（不管成功失敗）；None＝還沒查過。跟 wanted 不同就要馬上查（換了城市）
    fetched_for: Option<Source>,
    place: Option<City>,
    weather: Option<Value>,
    error: Option<String>,
    next_at: u64,
    is_loading: bool,
}

static LIVE: Mutex<Live> = Mutex::new(Live { wanted: None, fetched_for: None, place: None, weather: None, error: None, next_at: 0, is_loading: false });
/// 換了城市時叫醒排程
static LIVE_WAKE: Condvar = Condvar::new();
static IS_LIVE_STARTED: AtomicBool = AtomicBool::new(false);
/// 天氣、錯誤或「查詢中」變了：頁面重問 weather_live_current（weather-live.js 的 __paLiveWeatherChanged）
static LIVE_CHANGED: PageNotice = PageNotice::new("window.__paLiveWeatherChanged?.()");

/// 排程的下一步（純計算）
#[derive(Debug, PartialEq)]
enum NextStep {
    FetchNow,
    Sleep(Duration),
}

struct Schedule<'a> {
    now: u64,
    next_at: u64,
    wanted: &'a Source,
    fetched_for: &'a Option<Source>,
}

fn next_step(Schedule { now, next_at, wanted, fetched_for }: Schedule) -> NextStep {
    if fetched_for.as_ref() != Some(wanted) || now >= next_at {
        return NextStep::FetchNow;
    }
    NextStep::Sleep(Duration::from_millis((next_at - now).min(LIVE_MAX_SLEEP_MS)))
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as u64)
}

fn snapshot_of(live: &Live) -> Value {
    json!({ "place": live.place, "weather": live.weather, "error": live.error, "isLoading": live.is_loading })
}

fn cache_path() -> Option<PathBuf> {
    Some(crate::platform::app_dir()?.join(LIVE_CACHE_FILE))
}

/// 存檔的上次結果：{ source, place, weather, fetchedAt }
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cached {
    source: Source,
    place: City,
    weather: Value,
    fetched_at: u64,
}

fn read_cache() -> Option<Cached> {
    serde_json::from_str(&std::fs::read_to_string(cache_path()?).ok()?).ok()
}

fn write_cache(cached: &Cached) {
    let Some(path) = cache_path() else { return };
    // 存不進去只是下次開工坊要重查一次
    if let Err(e) = serde_json::to_string(cached).map_err(|e| e.to_string()).and_then(|text| std::fs::write(&path, text).map_err(|e| e.to_string())) {
        eprintln!("[weather] 天氣快取寫入失敗：{e}");
    }
}

fn place_of(source: &Source) -> Result<City, String> {
    if let Some(city) = source {
        return Ok(city.clone());
    }
    let position = locate()?;
    let coordinate = |key: &str| position[key].as_f64().ok_or_else(|| "拿不到目前位置".to_string());
    Ok(City { name: GPS_NAME.to_string(), lat: coordinate("lat")?, lon: coordinate("lon")? })
}

fn fetch_live(source: &Source) -> Result<(City, Value), String> {
    let place = place_of(source)?;
    let weather = fetch_weather(Coordinates { lat: place.lat, lon: place.lon })?;
    Ok((place, weather))
}

fn run_live(app: tauri::AppHandle) {
    loop {
        let Ok(mut live) = LIVE.lock() else { return };
        let step = next_step(Schedule { now: now_ms(), next_at: live.next_at, wanted: &live.wanted, fetched_for: &live.fetched_for });
        if let NextStep::Sleep(wait) = step {
            // 醒來（到時間或換了城市）再重新判斷
            drop(LIVE_WAKE.wait_timeout(live, wait));
            continue;
        }
        let source = live.wanted.clone();
        live.is_loading = true;
        drop(live);
        LIVE_CHANGED.send(&app);
        let result = fetch_live(&source);
        let Ok(mut live) = LIVE.lock() else { return };
        let now = now_ms();
        live.is_loading = false;
        live.fetched_for = Some(source.clone());
        match result {
            Ok((place, weather)) => {
                write_cache(&Cached { source, place: place.clone(), weather: weather.clone(), fetched_at: now });
                live.place = Some(place);
                live.weather = Some(weather);
                live.error = None;
                live.next_at = now + LIVE_REFRESH_MS;
            }
            Err(error) => {
                live.error = Some(error);
                live.next_at = now + LIVE_RETRY_MS;
            }
        }
        drop(live);
        LIVE_CHANGED.send(&app);
    }
}

/// 頁面要即時天氣了（或換了城市／改回定位）：記下要查哪裡，第一次呼叫時開始排程（先讀上次存的結果，畫面不用等網路）。
/// 回傳目前的狀態 { place, weather, error, isLoading }；之後有變由 __paLiveWeatherChanged 通知
#[tauri::command]
pub async fn weather_live_watch(app: tauri::AppHandle, city: Option<City>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let is_first = !IS_LIVE_STARTED.swap(true, Ordering::SeqCst);
        let cached = if is_first { read_cache() } else { None };
        let snapshot = {
            let mut live = LIVE.lock().map_err(|e| e.to_string())?;
            if let Some(Cached { source, place, weather, fetched_at }) = cached {
                live.fetched_for = Some(source);
                live.place = Some(place);
                live.weather = Some(weather);
                live.next_at = fetched_at + LIVE_REFRESH_MS;
            }
            live.wanted = city;
            snapshot_of(&live)
        };
        LIVE_WAKE.notify_all();
        if is_first {
            std::thread::spawn(move || run_live(app));
        }
        Ok(snapshot)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 目前的即時天氣（頁面收到 __paLiveWeatherChanged 時來問）
#[tauri::command]
pub async fn weather_live_current() -> Result<Value, String> {
    LIVE.lock().map(|live| snapshot_of(&live)).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn locate() -> Result<Value, String> {
    use windows::Devices::Geolocation::{GeolocationAccessStatus, Geolocator};
    let denied = "沒有開位置權限（Windows 設定 → 隱私權與安全性 → 位置，打開「讓桌面應用程式存取您的位置」）";
    let access = Geolocator::RequestAccessAsync().and_then(|operation| operation.join()).map_err(|e| format!("{denied}：{e}"))?;
    if access != GeolocationAccessStatus::Allowed {
        return Err(denied.to_string());
    }
    let position = Geolocator::new()
        .and_then(|locator| locator.GetGeopositionAsync())
        .and_then(|operation| operation.join())
        .and_then(|found| found.Coordinate())
        .and_then(|coordinate| coordinate.Point())
        .and_then(|point| point.Position())
        .map_err(|e| format!("拿不到目前位置：{e}"))?;
    Ok(json!({ "lat": coarse(position.Latitude), "lon": coarse(position.Longitude) }))
}

#[cfg(not(windows))]
fn locate() -> Result<Value, String> {
    Err("這個平台還不支援自動定位，請選城市".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn city_names_are_tried_with_city_suffix_and_both_tai_characters() {
        assert_eq!(name_variants("台北"), vec!["台北", "台北市", "臺北", "臺北市"]);
        assert_eq!(name_variants("高雄市"), vec!["高雄市"]);
        assert_eq!(name_variants(" Taoyuan "), vec!["Taoyuan"]);
    }

    #[test]
    fn coordinates_are_rounded_to_about_ten_kilometres() {
        assert_eq!(coarse(24.95678), 25.0);
        assert_eq!(coarse(121.23456), 121.2);
        assert_eq!(coarse(-33.86), -33.9);
    }

    #[test]
    fn clear_sky_draws_stars_only_at_night() {
        assert_eq!(look_of(0, true).effect, "none");
        assert_eq!(look_of(0, false).effect, "meteor");
        assert_eq!(look_of(1, false).effect, "meteor");
    }

    #[test]
    fn heavier_rain_and_snow_are_denser() {
        assert!(look_of(65, true).intensity > look_of(63, true).intensity);
        assert!(look_of(63, true).intensity > look_of(61, true).intensity);
        assert!(look_of(75, true).intensity > look_of(71, true).intensity);
        assert_eq!(look_of(65, true).effect, "rain");
        assert_eq!(look_of(75, false).effect, "snow");
    }

    #[test]
    fn storms_fog_and_clouds_have_their_own_effects() {
        assert_eq!(look_of(95, true).effect, "storm");
        assert_eq!(look_of(45, true).effect, "fog");
        assert_eq!(look_of(3, true).effect, "clouds");
        assert_eq!(look_of(1234, true).effect, "none");
    }

    fn city(name: &str) -> City {
        City { name: name.to_string(), lat: 25.0, lon: 121.5 }
    }

    #[test]
    fn live_weather_is_fetched_first_time_and_when_the_city_changes() {
        let schedule = |wanted: &Source, fetched_for: &Option<Source>| next_step(Schedule { now: 1_000, next_at: 999_999, wanted, fetched_for });
        assert_eq!(schedule(&None, &None), NextStep::FetchNow, "還沒查過");
        assert_eq!(schedule(&Some(city("台北")), &Some(None)), NextStep::FetchNow, "從定位換成城市");
        assert_eq!(schedule(&Some(city("台北")), &Some(Some(city("高雄")))), NextStep::FetchNow, "換了城市");
        assert!(matches!(schedule(&Some(city("台北")), &Some(Some(city("台北")))), NextStep::Sleep(_)), "同一個地方還沒到時間就等");
    }

    #[test]
    fn live_weather_waits_until_due_but_wakes_up_at_least_every_minute() {
        let fetched_for = Some(None);
        let at = |now: u64, next_at: u64| next_step(Schedule { now, next_at, wanted: &None, fetched_for: &fetched_for });
        assert_eq!(at(10_000, 10_000), NextStep::FetchNow, "到時間了");
        assert_eq!(at(10_001, 10_000), NextStep::FetchNow);
        assert_eq!(at(10_000, 40_000), NextStep::Sleep(Duration::from_millis(30_000)));
        assert_eq!(at(0, LIVE_REFRESH_MS), NextStep::Sleep(Duration::from_millis(LIVE_MAX_SLEEP_MS)), "睡久了要醒來對時鐘（電腦睡眠時單調時鐘不走）");
    }

    #[test]
    fn current_weather_is_mapped_for_the_page() {
        let weather = weather_of(&json!({ "weather_code": 63, "is_day": 0, "temperature_2m": 18.4 })).unwrap();
        assert_eq!(weather["effect"], "rain");
        assert_eq!(weather["isDay"], false);
        assert_eq!(weather["label"], "中雨");
        assert!(weather_of(&json!({})).is_err());
    }
}
