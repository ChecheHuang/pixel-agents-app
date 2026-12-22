// 終端機背景圖：內建世界各地景點的風景照，或使用者自己上傳的圖片。
// 圖上一律蓋一層終端機底色的半透明遮罩（濃度可調，最低 70%），確保字看得清楚。
// 終端機上方有一條工具列，右邊的「🎨 外觀 ▾」面板上半是全域配色主題，下半是背景（切換、匯入、刪除自己的圖片）。
// 工具列最左邊有個小箭頭可以整條收起（只留箭頭與模式切換鈕），終端機往上多出一截高度；收起與否記在 localStorage。
// 背景上可以加天氣動畫（terminal-weather.js）；選內建照片時自動換成搭配的天氣，之後可以自己改。
// 天氣選「📍 即時天氣」：照目前位置的真實天氣畫（weather-live.js 查、weather.rs 換成特效與密度），晚上背景調暗一點。
// 每個 agent 各自記一份（用 sessionId 存，接續同一個對話還在）；還沒設定過的 agent 沿用最近一次選的背景。
// 辦公室畫面（沒有終端機顯示時）房間外面的空白處也鋪同一張背景（用最近一次選的），在辦公室畫面選背景只改這份「最近選的」。
(() => {
  const SETTINGS_KEY = 'pixel-agents-app:terminal-bg';
  // 舊版只有一張自訂圖片；第一次載入時搬成圖片庫裡的一張
  const LEGACY_IMAGE_KEY = 'pixel-agents-app:terminal-bg-custom';
  const IMAGE_KEY_PREFIX = 'pixel-agents-app:terminal-bg-image:';
  const IMAGE_PRESET_PREFIX = 'image:';
  const SHOWN_AGENT_POLL_MS = 300;
  // 沒有任何變動訊號時的保底間隔（見 ticker.js 的 __paOnUiChange）
  const SHOWN_AGENT_IDLE_MS = 2000;
  const DEFAULT_SETTINGS = { preset: 'none', overlay: 0.85, weather: 'none' };
  const OVERLAY_MIN = 0.7;
  const OVERLAY_MAX = 0.95;
  const OVERLAY_STEP = 0.05;
  // 遮罩與沒放照片時的底色都用主題的終端機底色（theme.js 會換掉這個變數），換主題時跟著變
  const TERMINAL_BG = 'var(--color-bg-dark, #181828)';

  // 上傳的圖縮到長邊這麼大再存，localStorage 才放得下
  const CUSTOM_MAX_EDGE = 1920;
  const CUSTOM_JPEG_QUALITY = 0.85;

  const LAYER_CLASS = 'pa-term-bg';
  const BUTTON_CLASS = 'pa-term-bg-button';
  const ACTIVE_CLASS = 'pa-term-bg-on';
  const POPOVER_ID = 'pa-term-bg-popover';
  const TOPBAR_TOGGLE_CLASS = 'pa-topbar-toggle';
  const TOPBAR_KEY = 'pixel-agents-app:topbar-collapsed';
  const COLLAPSED_TOOLBAR_HEIGHT_PX = 28;

  // ---- 內建風景照 ----

  // 照片編進執行檔，由 Rust 的自訂協定 pa-bg 提供（main.rs 的 BACKGROUND_FILES）。
  // WebView2 把自訂協定對應成 http://<協定>.localhost，Mac 的 WKWebView 是 <協定>://localhost
  const PHOTO_BASE = /Windows/.test(navigator.userAgent) ? 'http://pa-bg.localhost' : 'pa-bg://localhost';
  // 來源都是 Unsplash（https://unsplash.com/license，免費使用、不需標示作者），id 是 images.unsplash.com 的照片編號
  const PRESETS = [
    { id: 'fuji', label: '日本・富士山', source: '1490806843957-31f4c9a91c65', weather: 'sakura' },
    { id: 'kyoto', label: '日本・京都八坂塔', source: '1493976040374-85c8e12f0c0e', weather: 'rain' },
    { id: 'moraine', label: '加拿大・夢蓮湖', source: '1493246507139-91e8fad9978e', weather: 'leaves' },
    { id: 'braies', label: '義大利・布拉耶斯湖', source: '1501785888041-af3ef285b470', weather: 'fireflies' },
    { id: 'paris', label: '法國・巴黎鐵塔', source: '1502602898657-3e91760cbb34', weather: 'rain' },
    { id: 'santorini', label: '希臘・聖托里尼', source: '1570077188670-e3a8d69ac5ff', weather: 'bubbles' },
    { id: 'iceland', label: '冰島・Vestrahorn 山', source: '1504829857797-ddff29c27927', weather: 'snow' },
    { id: 'bali', label: '印尼・峇里島海神廟', source: '1518548419970-58e3b4079ab2', weather: 'bubbles' },
    { id: 'wanaka', label: '紐西蘭・瓦納卡湖', source: '1494500764479-0c8f2919a3d8', weather: 'fireflies' },
    { id: 'aurora', label: '極光', source: '1531366936337-7c912a4589a7', weather: 'meteor' },
  ];
  const presetImage = (preset) => ({
    full: `${PHOTO_BASE}/${preset.id}.jpg`,
    thumb: `${PHOTO_BASE}/${preset.id}-thumb.jpg`,
  });

  // ---- 設定 ----

  const app = () => window.__pixelAgentsApp;
  const clampOverlay = (value) => Math.min(OVERLAY_MAX, Math.max(OVERLAY_MIN, Number(value) || DEFAULT_SETTINGS.overlay));
  const normalize = (settings) => ({ ...DEFAULT_SETTINGS, ...settings, overlay: clampOverlay(settings?.overlay) });

  // { last: 最近一次選的, agents: { [agent key]: 設定 } }；舊版只有一組 { preset, overlay }
  const readStore = () => {
    const saved = (() => {
      try {
        return JSON.parse(localStorage.getItem(SETTINGS_KEY) ?? '{}');
      } catch {
        return {};
      }
    })();
    const isLegacy = 'preset' in saved;
    return {
      last: normalize(isLegacy ? saved : saved.last),
      agents: app().dropStaleTempKeys(isLegacy ? {} : saved.agents ?? {}),
    };
  };
  const writeStore = (store) => localStorage.setItem(SETTINGS_KEY, JSON.stringify(store));

  // 有終端機顯示才算在看某個 agent；否則是辦公室畫面
  const isOfficeView = () => ![...document.querySelectorAll('.xterm')].some((el) => el.offsetParent !== null);

  const shownAgentKey = () => {
    if (isOfficeView()) return null;
    const { shownAgentId } = app().terminalState();
    return shownAgentId == null ? null : app().keyOf(shownAgentId);
  };

  // 還沒設定過的 agent 複製一份最近的背景給它，之後各改各的
  const settingsOf = (agentKey) => {
    const store = readStore();
    if (!agentKey) return store.last;
    if (store.agents[agentKey]) return normalize(store.agents[agentKey]);
    writeStore({ ...store, agents: { ...store.agents, [agentKey]: store.last } });
    return store.last;
  };

  const updateSettings = (patch) => {
    const store = readStore();
    const agentKey = shownAgentKey();
    const next = normalize({ ...(agentKey ? store.agents[agentKey] ?? store.last : store.last), ...patch });
    writeStore({ last: next, agents: agentKey ? { ...store.agents, [agentKey]: next } : store.agents });
    applyAll();
  };

  // ---- 圖片庫 ----

  const migrateLegacyImage = () => {
    const legacy = localStorage.getItem(LEGACY_IMAGE_KEY);
    if (!legacy) return;
    localStorage.setItem(`${IMAGE_KEY_PREFIX}legacy`, legacy);
    localStorage.removeItem(LEGACY_IMAGE_KEY);
    const store = readStore();
    const fixPreset = (settings) => (settings.preset === 'custom' ? { ...settings, preset: `${IMAGE_PRESET_PREFIX}legacy` } : settings);
    writeStore({
      last: fixPreset(store.last),
      agents: Object.fromEntries(Object.entries(store.agents).map(([key, value]) => [key, fixPreset(value)])),
    });
  };

  // id 是匯入時間，照順序編「我的圖片 1、2…」
  const savedImages = () =>
    Object.keys(localStorage)
      .filter((key) => key.startsWith(IMAGE_KEY_PREFIX))
      .map((key) => key.slice(IMAGE_KEY_PREFIX.length))
      // id 是匯入時間；舊版遷移來的 legacy 最早，排第一
      .map((id) => ({ id, order: id === 'legacy' ? 0 : Number(id) }))
      .sort((a, b) => a.order - b.order)
      .map(({ id }, i) => ({ id, label: `我的圖片 ${i + 1}`, url: localStorage.getItem(`${IMAGE_KEY_PREFIX}${id}`) }));

  const imageIdOf = (preset) => (preset.startsWith(IMAGE_PRESET_PREFIX) ? preset.slice(IMAGE_PRESET_PREFIX.length) : null);

  // 刪掉的圖片若有 agent 正在用，改回「無」
  const removeImage = (id) => {
    localStorage.removeItem(`${IMAGE_KEY_PREFIX}${id}`);
    const store = readStore();
    const drop = (settings) => (imageIdOf(settings.preset) === id ? { ...settings, preset: 'none' } : settings);
    writeStore({
      last: drop(store.last),
      agents: Object.fromEntries(Object.entries(store.agents).map(([key, value]) => [key, drop(value)])),
    });
    applyAll();
  };

  const backgroundOf = (settings) => {
    const imageId = imageIdOf(settings.preset);
    if (imageId) {
      const image = localStorage.getItem(`${IMAGE_KEY_PREFIX}${imageId}`);
      return image ? { url: image } : null;
    }
    const preset = PRESETS.find((p) => p.id === settings.preset);
    return preset ? { url: presetImage(preset).full } : null;
  };

  // ---- 套用到終端機 ----

  // 終端機上方讓出一條工具列放下拉選單，終端機本身往下移，不會被選單蓋住
  const TOOLBAR_HEIGHT_PX = 52;
  const AREA_CLASS = 'pa-term-bg-area';
  // 辦公室畫布的外層：自成一層，天氣畫布放在 z-index -1（背景照片上面、房間畫布下面）
  const OFFICE_HOST_CLASS = 'pa-office-weather-host';
  const STYLE = `
    .${OFFICE_HOST_CLASS} { isolation: isolate; }
    .${OFFICE_HOST_CLASS} > .pa-term-weather { z-index: -1; }
    .${AREA_CLASS} > .absolute.inset-4 { top: ${TOOLBAR_HEIGHT_PX}px !important; }
    /* 頂端列收起：名字、用量、外觀按鈕藏起來，終端機往上多出一截 */
    :root[data-pa-topbar="collapsed"] .${AREA_CLASS} > .absolute.inset-4 { top: ${COLLAPSED_TOOLBAR_HEIGHT_PX}px !important; }
    :root[data-pa-topbar="collapsed"] .pa-agent-name, :root[data-pa-topbar="collapsed"] .pa-usage, :root[data-pa-topbar="collapsed"] .${BUTTON_CLASS}:not(.pa-office-appearance) { display: none !important; }
    .${TOPBAR_TOGGLE_CLASS} {
      position: absolute; top: 8px; left: 4px; z-index: 21; width: 26px; height: 26px; padding: 0; box-sizing: border-box; cursor: pointer;
      display: flex; align-items: center; justify-content: center; font-size: 15px; line-height: 1;
      background: var(--color-bg, #1e1e2e); color: var(--color-text-muted, #ffffff80); border: 2px solid var(--color-border, #4a4a6a);
    }
    .${TOPBAR_TOGGLE_CLASS}:hover { color: var(--color-text, #ffffffe6); border-color: var(--color-text-muted, #ffffff80); }
    :root[data-pa-topbar="collapsed"] .${TOPBAR_TOGGLE_CLASS} { top: 1px; }
    .${ACTIVE_CLASS} .xterm .xterm-viewport { background-color: transparent !important; }
    .${LAYER_CLASS} { position: absolute; inset: 0; pointer-events: none; background-position: center; background-size: cover; }
    .${BUTTON_CLASS} {
      position: absolute; top: 8px; right: 16px; z-index: 20; height: 26px; padding: 0 8px;
      display: flex; align-items: center; gap: 6px; cursor: pointer; font: inherit; font-size: 14px;
      background: var(--color-bg, #1e1e2e); color: var(--color-text-muted, #ffffff80);
      border: 2px solid var(--color-border, #4a4a6a);
    }
    /* 辦公室畫面（沒有終端機時）右上角也放一顆，才改得到主題 */
    .${BUTTON_CLASS}.pa-office-appearance { position: fixed; z-index: 30; display: none; }
    .${BUTTON_CLASS}:hover, .${BUTTON_CLASS}[aria-expanded="true"] { color: var(--color-text, #ffffffe6); }
    #${POPOVER_ID} {
      position: fixed; z-index: 1000; padding: 6px 0; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font-size: 14px; display: flex; flex-direction: column;
    }
    #${POPOVER_ID} .pa-bg-item {
      display: flex; align-items: center; gap: 10px; width: 100%; padding: 4px 10px; box-sizing: border-box;
      cursor: pointer; background: transparent; color: inherit; font: inherit; border: 0; text-align: left;
    }
    #${POPOVER_ID} .pa-bg-item:hover { background: var(--color-panel-hover, #ffffff14); }
    #${POPOVER_ID} .pa-bg-item[aria-checked="true"] { color: var(--color-accent-bright, #8060ff); }
    #${POPOVER_ID} .pa-bg-item .pa-bg-name { flex: 1; }
    #${POPOVER_ID} .pa-bg-thumb {
      width: 48px; height: 27px; flex: none; display: flex; align-items: center; justify-content: center;
      background: var(--color-bg-dark, #181828) center / cover;
      border: 1px solid var(--color-border, #4a4a6a); color: var(--color-text-muted, #ffffff80);
    }
    #${POPOVER_ID} .pa-bg-divider { height: 2px; margin: 6px 0; background: var(--color-border, #4a4a6a); }
    #${POPOVER_ID} .pa-bg-row { display: flex; align-items: center; gap: 8px; padding: 4px 10px; }
    #${POPOVER_ID} .pa-bg-row input { flex: 1; min-width: 0; accent-color: var(--color-accent-bright, #8060ff); }
    #${POPOVER_ID} .pa-bg-error { color: var(--color-danger, #ff5a5a); font-size: 12px; padding: 4px 10px; }
    #${POPOVER_ID} .pa-bg-hint { color: var(--color-text-muted, #ffffff80); font-size: 12px; padding: 0 10px 4px; }
    #${POPOVER_ID} .pa-bg-remove { color: var(--color-text-muted, #ffffff80); padding: 0 2px; }
    #${POPOVER_ID} { width: 300px; max-height: calc(100vh - 80px); overflow-y: auto; }
    #${POPOVER_ID} .pa-theme-grid { display: grid; grid-template-columns: 1fr 1fr; gap: 4px; padding: 2px 8px 4px; }
    #${POPOVER_ID} .pa-theme-item {
      display: flex; align-items: center; gap: 8px; padding: 4px 6px; cursor: pointer; font: inherit; font-size: 13px; text-align: left;
      background: transparent; color: inherit; border: 1px solid transparent;
    }
    #${POPOVER_ID} .pa-theme-item:hover { background: var(--color-panel-hover, #ffffff14); }
    #${POPOVER_ID} .pa-theme-item[aria-checked="true"] { border-color: var(--color-accent-bright, #8060ff); color: var(--color-accent-bright, #8060ff); }
    #${POPOVER_ID} .pa-theme-swatch { flex: none; width: 24px; height: 24px; border: 1px solid var(--color-border, #4a4a6a); }
    #${POPOVER_ID} .pa-bg-section { color: var(--color-text-muted, #ffffff80); font-size: 12px; padding: 2px 10px; }
    #${POPOVER_ID} .pa-bg-remove:hover { color: var(--color-danger, #ff5a5a); }
    /* 頁面的像素字型沒有中文，中文退回系統字型、數字卻還是像素字型，混在一起數字特別小；選單統一用系統字型 */
    #${POPOVER_ID}, #${POPOVER_ID} *, .${BUTTON_CLASS}, .${BUTTON_CLASS} * { font-family: system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif !important; }
  `;

  const CARET_ICON = `<svg width="10" height="10" viewBox="0 0 5 5" fill="currentColor" shape-rendering="crispEdges" aria-hidden="true">
    <rect x="0" y="1" width="5" height="1"/><rect x="1" y="2" width="3" height="1"/><rect x="2" y="3" width="1" height="1"/>
  </svg>`;

  const backgroundLabelOf = (settings) => {
    const imageId = imageIdOf(settings.preset);
    if (imageId) return savedImages().find((image) => image.id === imageId)?.label ?? '無';
    return PRESETS.find((p) => p.id === settings.preset)?.label ?? '無';
  };
  // 即時天氣：特效 id、密度、要不要因為晚上調暗（純計算）；還沒查到天氣時先不畫
  const LIVE_WEATHER = 'live';
  // 晚上把背景遮罩加深多少（遮罩越濃背景越暗）
  const NIGHT_DIM = 0.08;
  const MAX_OVERLAY = 0.97;
  const resolveWeather = ({ weather, overlay, live }) => {
    if (weather !== LIVE_WEATHER) return { effectId: weather, intensity: 1, overlay };
    if (!live) return { effectId: 'none', intensity: 1, overlay };
    return { effectId: live.effect, intensity: live.intensity, overlay: live.isDay ? overlay : Math.min(MAX_OVERLAY, overlay + NIGHT_DIM) };
  };
  const liveWeather = () => window.__paLiveWeather ?? null;
  const labelOf = (settings) => {
    if (settings.weather === LIVE_WEATHER) return `${backgroundLabelOf(settings)}・即時天氣（${liveWeather()?.current()?.label ?? '查詢中'}）`;
    const weather = app().weather?.labelOf(settings.weather);
    return weather ? `${backgroundLabelOf(settings)}・${weather}` : backgroundLabelOf(settings);
  };

  // .xterm → 裁切容器 → absolute inset-4 → 終端機區（有 p-4 留白、position: relative）
  const terminalAreaOf = (xtermEl) => xtermEl.parentElement?.parentElement?.parentElement ?? null;
  const terminalAreas = () => [...new Set([...document.querySelectorAll('.xterm')].map(terminalAreaOf).filter(Boolean))];

  const paintArea = ({ area, background, overlay: chosenOverlay, weather, label }) => {
    const layer = area.querySelector(`:scope > .${LAYER_CLASS}`);
    const button = area.querySelector(`:scope > .${BUTTON_CLASS}`);
    if (button) button.title = `外觀：主題與背景（目前背景：${label}）`;
    if (weather === LIVE_WEATHER) liveWeather()?.ensure();
    const { effectId, intensity, overlay } = resolveWeather({ weather, overlay: chosenOverlay, live: liveWeather()?.current() });
    app().weather?.attach({ host: layer, effectId, intensity });
    // 終端機本身一律透明，底色由背景層畫：這樣天氣看得到，換主題時底色也跟著變
    area.classList.add(ACTIVE_CLASS);
    layer.style.backgroundColor = TERMINAL_BG;
    if (!background) {
      layer.style.backgroundImage = '';
      return;
    }
    const veil = `color-mix(in srgb, ${TERMINAL_BG} ${Math.round(overlay * 100)}%, transparent)`;
    layer.style.backgroundImage = `linear-gradient(${veil}, ${veil}), url("${background.url}")`;
  };

  // 辦公室畫面：畫布是透明的，房間外面的底色來自畫布的父元素，所以把背景圖直接鋪在它上面（畫布在上面，房間照常看得到）
  // 天氣也畫在辦公室背景上（跟背景一樣用最近選的設定，即時天氣與晚上調暗也一樣），而且畫在房間畫布底下：只出現在房間外面
  const office = { image: '', effectId: 'none', intensity: 1 };
  const applyOffice = () => {
    const host = document.querySelector('canvas.touch-none')?.parentElement;
    if (!host) return;
    // 天氣畫布跟同一種效果重複 attach 不會重設粒子；沒有天氣時會把畫布拿掉
    app().weather?.attach({ host, effectId: office.effectId, intensity: office.intensity });
    if (!host.classList.contains(OFFICE_HOST_CLASS)) host.classList.add(OFFICE_HOST_CLASS);
    if (host.dataset.paBg === office.image) return;
    host.dataset.paBg = office.image;
    host.style.backgroundImage = office.image;
    host.style.backgroundSize = 'cover';
    host.style.backgroundPosition = 'center';
  };
  const paintOffice = (settings) => {
    const background = backgroundOf(settings);
    if (settings.weather === LIVE_WEATHER) liveWeather()?.ensure();
    const { effectId, intensity, overlay } = resolveWeather({ weather: settings.weather, overlay: settings.overlay, live: liveWeather()?.current() });
    const veil = `color-mix(in srgb, ${TERMINAL_BG} ${Math.round(overlay * 100)}%, transparent)`;
    office.image = background ? `linear-gradient(${veil}, ${veil}), url("${background.url}")` : '';
    Object.assign(office, { effectId, intensity });
    applyOffice();
  };

  const applyAll = () => {
    paintOffice(readStore().last);
    const settings = settingsOf(shownAgentKey());
    const background = backgroundOf(settings);
    const label = labelOf(settings);
    terminalAreas().forEach((area) => paintArea({ area, background, overlay: settings.overlay, weather: settings.weather, label }));
  };

  // React 只管它自己建立的節點，外加的節點不會被它移除；背景層放最前面才會畫在終端機下面
  const decorateArea = (area) => {
    if (area.querySelector(`:scope > .${LAYER_CLASS}`)) return false;
    area.classList.add(AREA_CLASS);
    const layer = document.createElement('div');
    layer.className = LAYER_CLASS;
    area.prepend(layer);
    const button = document.createElement('button');
    button.type = 'button';
    button.className = BUTTON_CLASS;
    button.setAttribute('aria-haspopup', 'menu');
    button.setAttribute('aria-expanded', 'false');
    button.innerHTML = `<span class="pa-bg-current">🎨 外觀</span>${CARET_ICON}`;
    button.addEventListener('click', (event) => {
      event.stopPropagation();
      togglePopover(button);
    });
    area.appendChild(button);
    area.appendChild(topbarToggleOf());
    return true;
  };

  // ---- 頂端列收起／展開 ----

  const isTopbarCollapsed = () => document.documentElement.dataset.paTopbar === 'collapsed';
  const applyTopbar = (isCollapsed) => {
    document.documentElement.dataset.paTopbar = isCollapsed ? 'collapsed' : 'expanded';
    document.querySelectorAll(`.${TOPBAR_TOGGLE_CLASS}`).forEach((button) => {
      button.textContent = isCollapsed ? '▾' : '▴';
      button.title = isCollapsed ? '展開頂端列' : '收起頂端列（終端機多出一截高度）';
    });
    closePopover();
  };
  const topbarToggleOf = () => {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = TOPBAR_TOGGLE_CLASS;
    button.addEventListener('click', (event) => {
      event.stopPropagation();
      const next = !isTopbarCollapsed();
      applyTopbar(next);
      try {
        localStorage.setItem(TOPBAR_KEY, next ? '1' : '0');
      } catch {
        // 存不進去就只在這次開著的時候有效
      }
    });
    button.textContent = isTopbarCollapsed() ? '▾' : '▴';
    button.title = isTopbarCollapsed() ? '展開頂端列' : '收起頂端列（終端機多出一截高度）';
    return button;
  };

  const readTopbarCollapsed = () => {
    try {
      return localStorage.getItem(TOPBAR_KEY) === '1';
    } catch {
      return false;
    }
  };

  // ---- 外觀面板（主題＋背景）----

  const closePopover = () => {
    document.getElementById(POPOVER_ID)?.remove();
    document.querySelectorAll(`.${BUTTON_CLASS}`).forEach((b) => b.setAttribute('aria-expanded', 'false'));
  };

  const readImageFile = async (file) => {
    const bitmap = await createImageBitmap(file);
    const scale = Math.min(1, CUSTOM_MAX_EDGE / Math.max(bitmap.width, bitmap.height));
    const canvas = document.createElement('canvas');
    canvas.width = Math.round(bitmap.width * scale);
    canvas.height = Math.round(bitmap.height * scale);
    canvas.getContext('2d').drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    bitmap.close();
    return canvas.toDataURL('image/jpeg', CUSTOM_JPEG_QUALITY);
  };

  const menuItem = ({ label, thumbUrl, placeholder, isChecked, onPick, onRemove }) => {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'pa-bg-item';
    button.setAttribute('role', 'menuitemradio');
    button.setAttribute('aria-checked', String(isChecked));
    const thumb = document.createElement('span');
    thumb.className = 'pa-bg-thumb';
    if (thumbUrl) thumb.style.backgroundImage = `url("${thumbUrl}")`;
    if (!thumbUrl && placeholder) thumb.textContent = placeholder;
    const name = document.createElement('span');
    name.className = 'pa-bg-name';
    name.textContent = label;
    const check = document.createElement('span');
    check.textContent = isChecked ? '✓' : '';
    button.append(thumb, name, check);
    button.addEventListener('click', onPick);
    if (!onRemove) return button;
    const remove = document.createElement('span');
    remove.className = 'pa-bg-remove';
    remove.setAttribute('role', 'button');
    remove.title = `刪除${label}`;
    remove.textContent = '✕';
    remove.addEventListener('click', (event) => {
      event.stopPropagation();
      onRemove();
    });
    button.append(remove);
    return button;
  };

  const divider = () => {
    const line = document.createElement('div');
    line.className = 'pa-bg-divider';
    return line;
  };

  const renderPopover = (popover) => {
    const settings = settingsOf(shownAgentKey());
    const images = savedImages();
    popover.replaceChildren();

    const error = document.createElement('div');
    error.className = 'pa-bg-error';
    error.hidden = true;
    const showError = (message) => {
      error.textContent = message;
      error.hidden = false;
    };

    const fileInput = document.createElement('input');
    fileInput.type = 'file';
    fileInput.accept = 'image/*';
    fileInput.multiple = true;
    fileInput.hidden = true;
    // 一次可以選多張；逐張存，存不下的停在那張並說明，已存好的保留。目前 agent 套用最後成功的那張
    const saveImage = async ({ file, id }) => {
      const dataUrl = await readImageFile(file).catch(() => null);
      if (!dataUrl) throw new Error(`無法讀取「${file.name}」，請換一張試試`);
      try {
        localStorage.setItem(`${IMAGE_KEY_PREFIX}${id}`, dataUrl);
      } catch {
        throw new Error(`空間不夠存「${file.name}」，請先刪掉幾張或換小一點的`);
      }
      return id;
    };
    fileInput.addEventListener('change', async () => {
      const files = [...(fileInput.files ?? [])];
      if (files.length === 0) return;
      const batchId = Date.now();
      // id 用時間＋序號，排序就是匯入順序
      const result = await files.reduce(
        (chain, file, i) =>
          chain.then((saved) =>
            saved.error ? saved : saveImage({ file, id: String(batchId + i) }).then(
              (id) => ({ ...saved, lastId: id }),
              (error) => ({ ...saved, error }),
            ),
          ),
        Promise.resolve({ lastId: null, error: null }),
      );
      if (result.lastId) updateSettings({ preset: `${IMAGE_PRESET_PREFIX}${result.lastId}` });
      renderPopover(popover);
      if (result.error) showError(result.error.message);
    });

    const choose = (patch) => () => {
      updateSettings(patch);
      renderPopover(popover);
    };
    const pick = (preset) => choose({ preset });
    const presetItems = [
      menuItem({ label: '無', placeholder: '—', isChecked: settings.preset === 'none', onPick: pick('none') }),
      ...PRESETS.map((preset) =>
        menuItem({
          label: preset.label,
          thumbUrl: presetImage(preset).thumb,
          isChecked: settings.preset === preset.id,
          onPick: choose({ preset: preset.id, weather: preset.weather }),
        }),
      ),
    ];
    const imageItems = images.map((image) =>
      menuItem({
        label: image.label,
        thumbUrl: image.url,
        isChecked: settings.preset === `${IMAGE_PRESET_PREFIX}${image.id}`,
        onPick: pick(`${IMAGE_PRESET_PREFIX}${image.id}`),
        onRemove: () => {
          removeImage(image.id);
          renderPopover(popover);
        },
      }),
    );
    const imageHeader = document.createElement('div');
    imageHeader.className = 'pa-bg-section';
    imageHeader.textContent = images.length > 0 ? `我的圖片（${images.length} 張）` : '我的圖片';
    const importItem = menuItem({
      label: '匯入圖片…（可一次選多張）',
      placeholder: '＋',
      isChecked: false,
      onPick: () => fileInput.click(),
    });
    importItem.setAttribute('role', 'menuitem');
    importItem.removeAttribute('aria-checked');

    const sliderRow = document.createElement('label');
    sliderRow.className = 'pa-bg-row';
    const sliderLabel = document.createElement('span');
    sliderLabel.textContent = '遮罩濃度';
    const slider = document.createElement('input');
    slider.type = 'range';
    slider.min = String(OVERLAY_MIN);
    slider.max = String(OVERLAY_MAX);
    slider.step = String(OVERLAY_STEP);
    slider.value = String(settings.overlay);
    const sliderValue = document.createElement('span');
    const showValue = (value) => {
      sliderValue.textContent = `${Math.round(value * 100)}%`;
    };
    showValue(settings.overlay);
    slider.addEventListener('input', () => {
      const overlay = clampOverlay(slider.value);
      showValue(overlay);
      updateSettings({ overlay });
    });
    sliderRow.append(sliderLabel, slider, sliderValue);

    const hint = document.createElement('div');
    hint.className = 'pa-bg-hint';
    hint.textContent = '濃度越高字越清楚；最低 70%，避免背景蓋過文字';

    const themes = app().themes;
    const themeHeader = document.createElement('div');
    themeHeader.className = 'pa-bg-section';
    themeHeader.textContent = '主題（全部 agent 共用）';
    const themeGrid = document.createElement('div');
    themeGrid.className = 'pa-theme-grid';
    const currentThemeId = themes?.currentId();
    themeGrid.append(
      ...(themes?.list() ?? []).map((theme) => {
        const item = document.createElement('button');
        item.type = 'button';
        item.className = 'pa-theme-item';
        item.setAttribute('role', 'menuitemradio');
        item.setAttribute('aria-checked', String(theme.id === currentThemeId));
        const swatch = document.createElement('span');
        swatch.className = 'pa-theme-swatch';
        swatch.style.background = `linear-gradient(135deg, ${theme.swatch.bg} 50%, ${theme.swatch.accent} 50%)`;
        const name = document.createElement('span');
        name.textContent = theme.label;
        item.append(swatch, name);
        item.addEventListener('click', () => {
          // Rust 存檔後才會回頭換主題，面板上先把勾勾移過去
          themeGrid.querySelectorAll('.pa-theme-item').forEach((other) => other.setAttribute('aria-checked', String(other === item)));
          themes.choose(theme.id);
        });
        return item;
      }),
    );

    const scope = document.createElement('div');
    scope.className = 'pa-bg-section';
    scope.textContent = isOfficeView() ? '背景（辦公室與新開的 agent）' : '背景（目前這個 agent 與辦公室；新開的 agent 沿用最近選的）';

    // 圖片多的時候清單會很長，只讓清單捲動，濃度設定固定在下面
    const list = document.createElement('div');
    list.className = 'pa-bg-list';
    const weatherHeader = document.createElement('div');
    weatherHeader.className = 'pa-bg-section';
    weatherHeader.textContent = '天氣（選照片會自動搭配，可再改）';
    const weatherItems = [{ id: 'none', label: '無', icon: '—' }, { id: LIVE_WEATHER, label: '即時天氣（照目前位置的真實天氣）', icon: '📍' }, ...(app().weather?.EFFECTS ?? [])].map((effect) =>
      menuItem({ label: effect.label, placeholder: effect.icon, isChecked: settings.weather === effect.id, onPick: choose({ weather: effect.id }) }),
    );
    // 選了即時天氣：顯示目前查到的天氣與地點，可以改選城市、或改回用目前位置
    const live = liveWeather();
    const liveItems =
      settings.weather === LIVE_WEATHER && live
        ? [
            menuItem({ label: live.summary(), placeholder: '', isChecked: false, onPick: () => live.chooseCity() }),
            menuItem({ label: '選城市…', placeholder: '🔎', isChecked: false, onPick: () => live.chooseCity() }),
            ...(live.hasCity() ? [menuItem({ label: '改回用目前位置（Windows 定位）', placeholder: '📡', isChecked: false, onPick: () => live.useLocation() })] : []),
          ]
        : [];
    weatherItems.splice(2, 0, ...liveItems);

    list.append(...presetItems, divider(), imageHeader, ...imageItems, importItem, divider(), weatherHeader, ...weatherItems);

    popover.append(themeHeader, themeGrid, divider(), scope, list, divider(), sliderRow, hint, error, fileInput);
  };

  const createOfficeButton = () => {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = `${BUTTON_CLASS} pa-office-appearance`;
    button.title = '外觀：主題與背景';
    button.setAttribute('aria-haspopup', 'menu');
    button.setAttribute('aria-expanded', 'false');
    button.innerHTML = `<span class="pa-bg-current">🎨 外觀</span>${CARET_ICON}`;
    button.addEventListener('click', (event) => {
      event.stopPropagation();
      togglePopover(button);
    });
    return button;
  };

  // 辦公室畫面時 agent 卡片那一排在右邊、從最上面開始，會被右上角的外觀按鈕蓋住：往下讓出一格按鈕的高度。
  // 有終端機顯示時那一排在左邊，不用動
  const OFFICE_COLUMN_TOP_PX = 44;
  const nudgeAvatarColumn = (isOffice) => {
    const column = app().avatarColumn?.();
    if (!column) return;
    const isOnRight = column.getBoundingClientRect().left > window.innerWidth / 2;
    const wanted = isOffice && isOnRight ? `${OFFICE_COLUMN_TOP_PX}px` : '';
    if (column.style.paddingTop !== wanted) column.style.paddingTop = wanted;
  };

  // 辦公室畫面右上角可能已經有東西（agent 卡片、控制鈕）：往左退到它們旁邊，不要疊在一起
  const OFFICE_BUTTON_EDGE_PX = 16;
  const OFFICE_BUTTON_BAND_PX = 40;
  const placeOfficeButton = (button) => {
    // 右邊有瀏覽器右欄時（browser.js 把 #root 縮窄），以 #root 的右緣為準，不然會被右欄的網頁蓋住
    const rightEdge = document.getElementById('root')?.getBoundingClientRect().right || window.innerWidth;
    // 只看辦公室畫面的右半部：辦公室變窄時（例如右欄開著），左上角的縮放鈕不能算進來，不然外觀按鈕會一路退到左邊
    const office = document.querySelector('.pa-avatars-left > :nth-child(2)')?.getBoundingClientRect();
    const scanFrom = office?.width ? office.left + office.width / 2 : rightEdge / 2;
    // agent 的頭像卡片不是按鈕（是 div），要另外算進來，不然外觀按鈕會蓋在第一張卡片上
    const leftEdge = [...document.querySelectorAll('button, [role="button"], [data-pa-agent-id]')]
      // 右上角那排（🌐 📱 ☰，ui-kit.js 的 #pa-topbar）是貼著外觀按鈕排的，算進來的話兩邊會互推、一路往左跑
      .filter((other) => other !== button && other.offsetParent !== null && !other.closest('#pa-topbar'))
      .map((other) => other.getBoundingClientRect())
      .filter((rect) => rect.top < OFFICE_BUTTON_BAND_PX && rect.bottom > 0 && rect.left > scanFrom && rect.right <= rightEdge && rect.width < rightEdge / 3)
      .reduce((left, rect) => Math.min(left, rect.left), rightEdge);
    const right = Math.max(OFFICE_BUTTON_EDGE_PX + window.innerWidth - rightEdge, window.innerWidth - leftEdge + POPOVER_GAP_PX * 2);
    button.style.right = `${right}px`;
  };

  const POPOVER_GAP_PX = 4;
  const togglePopover = (button) => {
    if (document.getElementById(POPOVER_ID)) return closePopover();
    const popover = document.createElement('div');
    popover.id = POPOVER_ID;
    popover.setAttribute('role', 'menu');
    popover.addEventListener('click', (event) => event.stopPropagation());
    renderPopover(popover);
    document.body.appendChild(popover);
    const anchor = button.getBoundingClientRect();
    popover.style.top = `${anchor.bottom + POPOVER_GAP_PX}px`;
    popover.style.left = `${Math.max(POPOVER_GAP_PX, anchor.right - popover.offsetWidth)}px`;
    button.setAttribute('aria-expanded', 'true');
  };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = STYLE;
    document.head.appendChild(style);

    const decorateAll = () => {
      const isAdded = terminalAreas().map(decorateArea).some(Boolean);
      if (isAdded) applyAll();
    };
    migrateLegacyImage();
    applyTopbar(readTopbarCollapsed());
    const officeButton = createOfficeButton();
    document.body.appendChild(officeButton);
    new MutationObserver(decorateAll).observe(document.body, { childList: true, subtree: true });
    // 切換 agent、改視窗大小時才需要重對；沒有訊號時慢慢檢查就好
    let shownKey = null;
    const syncShown = () => {
      // 有終端機顯示時，外觀按鈕在終端機工具列上；沒有（辦公室畫面）才顯示右上角這顆
      applyOffice();
      placeOfficeButton(officeButton);
      const isOffice = isOfficeView();
      officeButton.style.display = isOffice ? 'flex' : 'none';
      nudgeAvatarColumn(isOffice);
      const key = shownAgentKey();
      if (key === shownKey) return;
      shownKey = key;
      closePopover();
      applyAll();
    };
    // 先對一次，不等第一次輪詢：不然剛開啟時外觀按鈕（與貼著它的 🌐 📱 ☰）晚一拍才出現
    syncShown();
    window.__paTopbar?.place();
    window.__paOnUiChange({ task: syncShown, pollMs: SHOWN_AGENT_POLL_MS, idleMs: SHOWN_AGENT_IDLE_MS });
    // 拿到 sessionId 後，把先用暫時 key 存的設定搬過去
    // 即時天氣查到新的：重畫背景；外觀面板開著就更新上面顯示的天氣
    window.__paLiveWeather?.onChange(() => {
      applyAll();
      const popover = document.getElementById(POPOVER_ID);
      if (popover) renderPopover(popover);
    });
    app().onSessionsChange(() => {
      const store = readStore();
      writeStore({ ...store, agents: app().adoptTempKeys(store.agents) });
      applyAll();
    });
    document.addEventListener('click', closePopover);
    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') closePopover();
    });
    decorateAll();
  };

  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
