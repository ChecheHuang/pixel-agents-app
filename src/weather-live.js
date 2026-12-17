// 即時天氣（Rust 端見 weather.rs）：終端機背景的天氣選「📍 即時天氣」時，照目前位置的真實天氣畫特效（terminal-bg.js 來問）。
// - 位置：使用者選過城市就用城市；沒選過用 Windows 定位服務（沒開位置權限就請使用者選城市）
// - 天氣：每 30 分鐘查一次（視窗看不到時不查）；上次的結果記在 localStorage，開啟時先用，畫面不用等網路
// - 只有真的有 session 選了即時天氣才開始查（terminal-bg.js 呼叫 ensure）
// 掛在 window.__paLiveWeather：ensure()、current()、summary()、chooseCity()、useLocation()、onChange(listener)
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  // 使用者選的城市 { name, lat, lon }；沒有＝用 Windows 定位
  const CITY_KEY = 'pixel-agents-app:live-weather-city';
  // 上次查到的 { place, weather, fetchedAt }
  const CACHE_KEY = 'pixel-agents-app:live-weather-cache';
  const REFRESH_MS = 30 * 60 * 1000;
  // 查不到（沒網路、沒權限）時，過幾分鐘再試
  const RETRY_MS = 5 * 60 * 1000;
  const CHECK_MS = 60 * 1000;
  const GPS_NAME = '目前位置';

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

  const cache = readJson(CACHE_KEY);
  // nextAt：下次該查的時間（查到後 30 分鐘、查不到 5 分鐘）
  const state = { place: cache?.place ?? null, weather: cache?.weather ?? null, error: null, nextAt: (cache?.fetchedAt ?? 0) + REFRESH_MS, isLoading: false, isStarted: false };
  const listeners = [];
  const notify = () => listeners.forEach((listener) => listener());

  const placeOf = async () => {
    const city = readJson(CITY_KEY);
    if (city) return city;
    const position = await invoke('weather_locate');
    return { name: GPS_NAME, lat: position.lat, lon: position.lon };
  };

  const refresh = async () => {
    if (state.isLoading) return;
    state.isLoading = true;
    try {
      const place = await placeOf();
      const weather = await invoke('weather_fetch', { lat: place.lat, lon: place.lon });
      Object.assign(state, { place, weather, error: null, nextAt: Date.now() + REFRESH_MS });
      writeJson({ key: CACHE_KEY, value: { place, weather, fetchedAt: Date.now() } });
    } catch (error) {
      Object.assign(state, { error: String(error?.message ?? error), nextAt: Date.now() + RETRY_MS });
    } finally {
      state.isLoading = false;
      notify();
    }
  };
  const check = () => Date.now() >= state.nextAt && refresh();

  // 有 session 選了即時天氣才開始：馬上查一次（到期的話），之後每分鐘看一次到期沒（視窗看不到時不跑）
  const ensure = () => {
    if (state.isStarted) return;
    state.isStarted = true;
    check();
    window.__paEvery(check, CHECK_MS);
  };
  const refreshNow = () => {
    state.nextAt = 0;
    refresh();
  };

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
    refreshNow();
  };
  // 改回用 Windows 定位
  const useLocation = () => {
    writeJson({ key: CITY_KEY, value: null });
    refreshNow();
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
