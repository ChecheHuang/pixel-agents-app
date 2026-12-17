//! 即時天氣（前端是 weather-live.js）：Windows 定位服務拿目前位置、Open-Meteo 查天氣與搜尋城市，
//! 把天氣代碼換成終端機背景的天氣特效（terminal-weather.js）與密度。
//! 隱私：座標只留到小數第一位（約 10 公里）再送出；查天氣只送座標，不送其他資料。

use serde_json::{json, Value};
use std::time::Duration;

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

/// 查這個位置現在的天氣：{ code, isDay, temp, effect, intensity, label }
#[tauri::command]
pub async fn weather_fetch(lat: f64, lon: f64) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let request = agent()
            .get(FORECAST_URL)
            .query("latitude", coarse(lat).to_string())
            .query("longitude", coarse(lon).to_string())
            .query("current", "weather_code,temperature_2m,is_day")
            .query("timezone", "auto");
        weather_of(&get_json(request)?["current"])
    })
    .await
    .map_err(|e| e.to_string())?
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

    #[test]
    fn current_weather_is_mapped_for_the_page() {
        let weather = weather_of(&json!({ "weather_code": 63, "is_day": 0, "temperature_2m": 18.4 })).unwrap();
        assert_eq!(weather["effect"], "rain");
        assert_eq!(weather["isDay"], false);
        assert_eq!(weather["label"], "中雨");
        assert!(weather_of(&json!({})).is_err());
    }
}
