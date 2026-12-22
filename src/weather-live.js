// 即時天氣（Rust 端見 weather.rs）：終端機背景的天氣選「📍 即時天氣」時，照目前位置的真實天氣畫特效（terminal-bg.js 來問）。
// - 位置：使用者選過城市就用城市；沒選過用 Windows 定位服務（沒開位置權限就請使用者選城市）
// - 排程與快取都在 Rust（weather_live_watch）：每 30 分鐘查一次、上次的結果存檔，開啟時先用，畫面不用等網路；
//   結果變了 Rust 通知（__paLiveWeatherChanged）才重問，頁面不定時跑任何東西
// - 只有真的有 session 選了即時天氣才開始查（terminal-bg.js 呼叫 ensure）
// 掛在 window.__paLiveWeather：ensure()、current()、summary()、chooseCity()、useLocation()、onChange(listener)
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  // 使用者選的城市 { name, lat, lon }；沒有＝用 Windows 定位。留在頁面是因為它跟著設定一起匯出（settings-backup.js）
  const CITY_KEY = 'pixel-agents-app:live-weather-city';
  // 舊版存在頁面的天氣快取：快取搬到 Rust 了，清掉
  const LEGACY_CACHE_KEY = 'pixel-agents-app:live-weather-cache';

  const readJson = (key) => {
    try {
      return JSON.parse(localStorage.getItem(key) ?? 'null');
    } catch {
      return null;
    }
  };
  const writeJson = ({ key, value }) => {
    try {
      if (value == null) localStorage.removeItem(key);
      else localStorage.setItem(key, JSON.stringify(value));
    } catch {
      // 存不進去就只在這次開著的時候有效
    }
  };
  writeJson({ key: LEGACY_CACHE_KEY, value: null });

  // 跟 Rust 的 weather_live_current 同一個形狀；key 用來判斷有沒有變
  const state = { place: null, weather: null, error: null, isLoading: false, key: '', isStarted: false };
  const listeners = [];
  const notify = () => listeners.forEach((listener) => listener());

  const apply = (snapshot) => {
    const key = JSON.stringify(snapshot);
    if (key === state.key) return;
    Object.assign(state, { place: snapshot.place ?? null, weather: snapshot.weather ?? null, error: snapshot.error ?? null, isLoading: Boolean(snapshot.isLoading), key });
    notify();
  };
  const reportError = (error) => apply({ place: state.place, weather: state.weather, error: String(error?.message ?? error), isLoading: false });
  // 告訴 Rust 要查哪裡（第一次呼叫時 Rust 開始排程）；換城市後 Rust 會馬上重查
  const watch = () => invoke('weather_live_watch', { city: readJson(CITY_KEY) }).then(apply, reportError);

  // 有 session 選了即時天氣才開始
  const ensure = () => {
    if (state.isStarted) return;
    state.isStarted = true;
    watch();
  };
  window.__paLiveWeatherChanged = () => invoke('weather_live_current').then(apply, () => {});

  // 手動選城市：輸入名稱 → 從搜尋結果挑一個
  const chooseCity = async () => {
    const ui = window.__paUi;
    const name = await ui.ask({ title: '即時天氣：選城市', lines: ['輸入城市名稱，例如：台北、高雄、東京。', '中文找不到的話改用英文（例如 Taoyuan、Taichung）。'], placeholder: '城市名稱', okText: '搜尋' });
    if (!name) return;
    const found = await invoke('weather_search', { name }).catch((error) => {
      ui.notice({ title: '搜尋失敗', lines: [String(error?.message ?? error)] });
      return null;
    });
    if (!found) return;
    if (found.length === 0) return ui.notice({ title: '找不到這個城市', lines: [`沒有找到「${name}」，改用英文名稱再試試（例如 Taoyuan）。`] });
    const picked = await ui.choose({ title: '是哪一個？', options: found.map((place) => ({ text: place.region ? `${place.name}（${place.region}）` : place.name, value: place })) });
    if (!picked) return;
    writeJson({ key: CITY_KEY, value: { name: picked.name, lat: picked.lat, lon: picked.lon } });
    state.isStarted = true;
    watch();
  };
  // 改回用 Windows 定位
  const useLocation = () => {
    writeJson({ key: CITY_KEY, value: null });
    state.isStarted = true;
    watch();
  };

  // 給外觀面板顯示：「📍 桃園・小雨 18°C」；查不到時說原因
  const summary = () => {
    if (state.error && !state.weather) return `📍 ${state.error}`;
    if (!state.weather) return state.isLoading ? '📍 查詢天氣中…' : '📍 還沒查到天氣';
    const temp = state.weather.temp == null ? '' : ` ${Math.round(state.weather.temp)}°C`;
    return `📍 ${state.place?.name ?? ''}・${state.weather.label}${temp}`;
  };

  window.__paLiveWeather = {
    ensure,
    // { effect, intensity, isDay, label, temp, code }；還沒查到＝null
    current: () => state.weather,
    summary,
    error: () => state.error,
    hasCity: () => Boolean(readJson(CITY_KEY)),
    chooseCity,
    useLocation,
    onChange: (listener) => listeners.push(listener),
  };
})();
