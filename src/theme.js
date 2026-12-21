// 全域配色主題：覆寫 pixel-agents 頁面的 --color-* 變數（整個介面都靠這些變數上色）。
// 選哪套由 Rust 記在 app 資料夾的 theme 檔（選單「視窗 → 主題」），啟動時以 window.__PA_THEME 帶進來；
// 選單切換時 Rust 呼叫 __pixelAgentsApp.setTheme(id)。狀態顏色（警告、錯誤、執行中）各主題共用，維持一眼可辨。
// 淡色主題與 Dracula 另外換終端機的文字配色；Claude 自己的畫面由 Rust 寫進 claude-settings.json 的 theme（淡色用 light、Dracula 用 dark-ansi）。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const STYLE_ID = 'pa-theme';
  const DEFAULT_THEME = 'purple';

  // 頁面預設就是紫色，不覆寫；其他每套都給齊底色、面板、邊框、強調色與辦公室預覽的地板牆面
  const THEMES = {
    purple: null,
    ocean: {
      bg: '#14202e', 'bg-dark': '#0f1824', 'bg-thumb': '#1f2f42', border: '#3a5878',
      accent: '#1f78d1', 'accent-bright': '#4fa3ff', panel: '#182838', 'panel-hover': '#22374d',
      'btn-bg': '#22354a', 'btn-hover': '#2f4a66', 'active-bg': '#173a63',
      'preview-floor': '#2a3d52', 'preview-floor-alt': '#25374a', 'preview-wall': '#1d2c3d', 'preview-wall-seam': '#18253a',
      'text-muted-solid': '#7f9ab5', shadow: '#060c14',
    },
    forest: {
      bg: '#17221b', 'bg-dark': '#121b15', 'bg-thumb': '#223127', border: '#3f5e48',
      accent: '#2f9e5a', 'accent-bright': '#5fd08a', panel: '#1b2a20', 'panel-hover': '#25392c',
      'btn-bg': '#25362a', 'btn-hover': '#324a39', 'active-bg': '#1d4a2d',
      'preview-floor': '#2e4234', 'preview-floor-alt': '#293b2e', 'preview-wall': '#203026', 'preview-wall-seam': '#1b2a20',
      'text-muted-solid': '#85a68f', shadow: '#070d09',
    },
    sakura: {
      bg: '#2a1c25', 'bg-dark': '#22161e', 'bg-thumb': '#3a2733', border: '#6e4a60',
      accent: '#d4507f', 'accent-bright': '#ff8fb5', panel: '#311f2b', 'panel-hover': '#42293a',
      'btn-bg': '#3d2836', 'btn-hover': '#56384b', 'active-bg': '#5a2442',
      'preview-floor': '#4a3442', 'preview-floor-alt': '#432e3c', 'preview-wall': '#35242f', 'preview-wall-seam': '#2e1f29',
      'text-muted-solid': '#b08aa0', shadow: '#12090f',
    },
    amber: {
      bg: '#26201a', 'bg-dark': '#1e1914', 'bg-thumb': '#352c23', border: '#6a5640',
      accent: '#d9811e', 'accent-bright': '#ffb14d', panel: '#2d251e', 'panel-hover': '#3d3228',
      'btn-bg': '#382e24', 'btn-hover': '#4f4132', 'active-bg': '#54381a',
      'preview-floor': '#463a2e', 'preview-floor-alt': '#3f3429', 'preview-wall': '#322920', 'preview-wall-seam': '#2b231b',
      'text-muted-solid': '#ab9478', shadow: '#0f0b07',
    },
    mono: {
      bg: '#1c1c1c', 'bg-dark': '#141414', 'bg-thumb': '#2a2a2a', border: '#555555',
      accent: '#8a8a8a', 'accent-bright': '#e0e0e0', panel: '#222222', 'panel-hover': '#303030',
      'btn-bg': '#2e2e2e', 'btn-hover': '#444444', 'active-bg': '#3a3a3a',
      'preview-floor': '#3a3a3a', 'preview-floor-alt': '#333333', 'preview-wall': '#282828', 'preview-wall-seam': '#222222',
      'text-muted-solid': '#9a9a9a', 'text-on-accent': '#111', shadow: '#050505',
    },
    // 配色取自 Dracula 官方規格（https://draculatheme.com/spec）：底 #282a36、選取 #44475a、字 #f8f8f2、註解 #6272a4、紫 #bd93f9、粉 #ff79c6
    dracula: {
      bg: '#282a36', 'bg-dark': '#21222c', 'bg-thumb': '#343746', border: '#6272a4',
      accent: '#bd93f9', 'accent-bright': '#ff79c6', panel: '#2d2f3d', 'panel-hover': '#44475a',
      'btn-bg': '#343746', 'btn-hover': '#44475a', 'active-bg': '#44475a',
      text: '#f8f8f2', 'text-muted': '#f8f8f299', 'text-solid': '#f8f8f2',
      'preview-floor': '#3a3c4e', 'preview-floor-alt': '#343746', 'preview-wall': '#2b2d3a', 'preview-wall-seam': '#252733',
      'text-muted-solid': '#6272a4', 'text-on-accent': '#282a36', shadow: '#0b0b0f',
    },
    latte: {
      bg: '#f3ece2', 'bg-dark': '#faf6f0', 'bg-thumb': '#e6dccf', border: '#c7b49d',
      accent: '#8b5e3c', 'accent-bright': '#a86a3a', panel: '#ede3d6', 'panel-hover': '#e3d6c6',
      'btn-bg': '#e6dccf', 'btn-hover': '#d8c9b6', 'active-bg': '#ead2bb',
      text: '#3b2f26', 'text-muted': '#3b2f2699', 'text-solid': '#3b2f26', 'text-muted-solid': '#8a7764', 'text-on-accent': '#fff',
      'reset-text': '#8b3a3a', 'preview-floor': '#e2d5c4', 'preview-floor-alt': '#dacbb8', 'preview-wall': '#cdbba5', 'preview-wall-seam': '#c2ae96',
      shadow: '#8a776455', 'text-shadow': '#ffffff00',
    },
    mint: {
      bg: '#ebf5ef', 'bg-dark': '#f6fbf8', 'bg-thumb': '#d8eadf', border: '#a5c7b3',
      accent: '#2e8b57', 'accent-bright': '#33a066', panel: '#e1f0e7', 'panel-hover': '#d3e8db',
      'btn-bg': '#d8eadf', 'btn-hover': '#c4dfce', 'active-bg': '#c9e7d5',
      text: '#1f3a2c', 'text-muted': '#1f3a2c99', 'text-solid': '#1f3a2c', 'text-muted-solid': '#668573', 'text-on-accent': '#fff',
      'reset-text': '#8b3a3a', 'preview-floor': '#d3e6da', 'preview-floor-alt': '#c9dfd1', 'preview-wall': '#b8d3c3', 'preview-wall-seam': '#abc9b7',
      shadow: '#66857355', 'text-shadow': '#ffffff00',
    },
    // 以下四套深色著重「字清楚、眼睛不累」：字色拉亮、說明文字（muted）也提高對比
    nord: {
      bg: '#2e3440', 'bg-dark': '#242933', 'bg-thumb': '#3b4252', border: '#4c566a',
      accent: '#5e81ac', 'accent-bright': '#88c0d0', panel: '#333a47', 'panel-hover': '#434c5e',
      'btn-bg': '#3b4252', 'btn-hover': '#4c566a', 'active-bg': '#434c5e',
      text: '#eceff4', 'text-muted': '#eceff4b3', 'text-solid': '#eceff4', 'text-muted-solid': '#a3aec2', 'text-on-accent': '#fff',
      'preview-floor': '#3b4252', 'preview-floor-alt': '#363d4b', 'preview-wall': '#2b303b', 'preview-wall-seam': '#262b35', shadow: '#12151b',
    },
    gruvbox: {
      bg: '#282828', 'bg-dark': '#1d2021', 'bg-thumb': '#3c3836', border: '#665c54',
      accent: '#d79921', 'accent-bright': '#fabd2f', panel: '#32302f', 'panel-hover': '#3c3836',
      'btn-bg': '#3c3836', 'btn-hover': '#504945', 'active-bg': '#504945',
      text: '#ebdbb2', 'text-muted': '#ebdbb2b3', 'text-solid': '#ebdbb2', 'text-muted-solid': '#a89984', 'text-on-accent': '#282828',
      'preview-floor': '#3c3836', 'preview-floor-alt': '#363230', 'preview-wall': '#2d2b2a', 'preview-wall-seam': '#252322', shadow: '#0c0c0c',
    },
    tokyo: {
      bg: '#1a1b26', 'bg-dark': '#16161e', 'bg-thumb': '#24283b', border: '#414868',
      accent: '#7aa2f7', 'accent-bright': '#bb9af7', panel: '#1f2335', 'panel-hover': '#292e42',
      'btn-bg': '#24283b', 'btn-hover': '#343b58', 'active-bg': '#2f3a5e',
      text: '#c0caf5', 'text-muted': '#c0caf5b3', 'text-solid': '#c0caf5', 'text-muted-solid': '#8089b3', 'text-on-accent': '#1a1b26',
      'preview-floor': '#292e42', 'preview-floor-alt': '#24283b', 'preview-wall': '#1f2335', 'preview-wall-seam': '#1a1d2d', shadow: '#08090f',
    },
    contrast: {
      bg: '#000000', 'bg-dark': '#000000', 'bg-thumb': '#1a1a1a', border: '#8a8a8a',
      accent: '#ffd400', 'accent-bright': '#ffee58', panel: '#0a0a0a', 'panel-hover': '#222222',
      'btn-bg': '#1a1a1a', 'btn-hover': '#333333', 'active-bg': '#3a3300',
      text: '#ffffff', 'text-muted': '#ffffffcc', 'text-solid': '#ffffff', 'text-muted-solid': '#c8c8c8', 'text-on-accent': '#000',
      'preview-floor': '#2a2a2a', 'preview-floor-alt': '#222222', 'preview-wall': '#151515', 'preview-wall-seam': '#0e0e0e', shadow: '#000000',
    },
    snow: {
      bg: '#f6f7f9', 'bg-dark': '#ffffff', 'bg-thumb': '#e6e9ee', border: '#c3c9d2',
      accent: '#2f6fdb', 'accent-bright': '#2a62c4', panel: '#eef0f4', 'panel-hover': '#e1e5eb',
      'btn-bg': '#e6e9ee', 'btn-hover': '#d6dbe3', 'active-bg': '#d4e2fb',
      text: '#1d232b', 'text-muted': '#1d232b99', 'text-solid': '#1d232b', 'text-muted-solid': '#6a7482', 'text-on-accent': '#fff',
      'reset-text': '#8b3a3a', 'preview-floor': '#e3e7ed', 'preview-floor-alt': '#dadfe7', 'preview-wall': '#cdd3dc', 'preview-wall-seam': '#c1c8d3',
      shadow: '#6a748255', 'text-shadow': '#ffffff00',
    },
  };
  const LIGHT_THEMES = new Set(['latte', 'mint', 'snow']);
  // 外觀面板列出的主題：名稱跟 Rust 選單（main.rs 的 THEMES）一致；swatch 是色塊預覽（底色、強調色）
  const THEME_LABELS = {
    purple: '夜幕紫（預設）', ocean: '深海藍', forest: '森林綠', sakura: '櫻花粉',
    amber: '琥珀橘', mono: '黑白', dracula: 'Dracula', latte: '奶茶米白（淡色）', mint: '薄荷綠（淡色）',
    nord: 'Nord 冷灰藍', gruvbox: 'Gruvbox 暖棕', tokyo: 'Tokyo Night', contrast: '高對比（黑底白字）', snow: '雪白（淡色）',
  };
  const PURPLE_SWATCH = { bg: '#1e1e2e', accent: '#5b4bd5' };

  // 淺底用的終端機文字配色；深色主題還原 pixel-agents 原本的配色
  const LIGHT_TERMINAL_COLORS = {
    foreground: '#2b2b2b', cursor: '#555555', cursorAccent: '#ffffff', selectionBackground: '#0000002a',
    black: '#2e2e2e', red: '#c4352f', green: '#2f7d3b', yellow: '#946200', blue: '#1f5fbf', magenta: '#9b3fa3', cyan: '#127780', white: '#707070',
    brightBlack: '#808080', brightRed: '#d9473f', brightGreen: '#3a944a', brightYellow: '#a87400', brightBlue: '#2f73d6', brightMagenta: '#b04fb8', brightCyan: '#1a8f99', brightWhite: '#9a9a9a',
  };
  // Dracula 的終端機 16 色；搭配 Claude 的 dark-ansi 主題（main.rs 的 claude_settings_json），Claude 的字也會用這套顏色。
  // 背景不換：終端機底色交給 terminal-bg.js（跟著 --color-bg-dark）
  const DRACULA_TERMINAL_COLORS = {
    foreground: '#f8f8f2', cursor: '#f8f8f2', cursorAccent: '#282a36', selectionBackground: '#44475a',
    black: '#21222c', red: '#ff5555', green: '#50fa7b', yellow: '#f1fa8c', blue: '#bd93f9', magenta: '#ff79c6', cyan: '#8be9fd', white: '#f8f8f2',
    brightBlack: '#6272a4', brightRed: '#ff6e6e', brightGreen: '#69ff94', brightYellow: '#ffffa5', brightBlue: '#d6acff', brightMagenta: '#ff92df', brightCyan: '#a4ffff', brightWhite: '#ffffff',
  };
  // 有自己終端機配色的主題；其他深色主題還原 pixel-agents 原本的配色
  const TERMINAL_COLORS = { latte: LIGHT_TERMINAL_COLORS, mint: LIGHT_TERMINAL_COLORS, snow: LIGHT_TERMINAL_COLORS, dracula: DRACULA_TERMINAL_COLORS };
  const originalTerminalThemes = new WeakMap();
  const state = { id: null };

  const paintTerminals = () => {
    const terminalOf = window.__pixelAgentsApp.terminalOf;
    if (!terminalOf) return;
    const colors = TERMINAL_COLORS[state.id];
    document.querySelectorAll('.xterm').forEach((xtermEl) => {
      const terminal = terminalOf(xtermEl);
      if (!terminal) return;
      if (!originalTerminalThemes.has(terminal)) originalTerminalThemes.set(terminal, { ...terminal.options.theme });
      const original = originalTerminalThemes.get(terminal);
      const wanted = colors ? { ...original, ...colors } : original;
      // 用游標色一起比：Dracula 與原本配色的前景色可能相同，只比前景會漏換
      const current = terminal.options.theme;
      if (current?.foreground !== wanted.foreground || current?.cursor !== wanted.cursor || current?.blue !== wanted.blue) terminal.options.theme = wanted;
    });
  };
  // 新開的終端機也要套上；只在顏色不對時才改，平常幾乎沒有成本
  const TERMINAL_CHECK_MS = 1000;

  const cssOf = (theme) => {
    if (!theme) return '';
    const vars = Object.entries(theme).map(([name, value]) => `--color-${name}: ${value} !important;`).join(' ');
    return `:root, html, body { ${vars} }`;
  };

  const codePaletteOf = (id) => (LIGHT_THEMES.has(id) ? 'light' : id === 'dracula' ? 'dracula' : 'dark');

  const setTheme = (id) => {
    const theme = THEMES[id] ?? THEMES[DEFAULT_THEME];
    const style =
      document.getElementById(STYLE_ID) ??
      (() => {
        const created = document.createElement('style');
        created.id = STYLE_ID;
        document.head.append(created);
        return created;
      })();
    style.textContent = cssOf(theme);
    state.id = THEMES[id] === undefined ? DEFAULT_THEME : id;
    // 淺色主題的標記：Git 面板等自己上色的地方靠它換一套對比夠的顏色
    document.documentElement.dataset.paLight = String(LIGHT_THEMES.has(state.id));
    // 檢視與 diff 的程式碼配色（Rust 的 highlight::Palette）；變了 git-files.js、git.js 會重新要
    document.documentElement.dataset.paCode = codePaletteOf(state.id);
    paintTerminals();
  };
  window.__paEvery(paintTerminals, TERMINAL_CHECK_MS);

  window.__pixelAgentsApp.setTheme = setTheme;
  window.__pixelAgentsApp.themes = {
    list: () => Object.keys(THEME_LABELS).map((id) => ({ id, label: THEME_LABELS[id], swatch: THEMES[id] ? { bg: THEMES[id].bg, accent: THEMES[id].accent } : PURPLE_SWATCH })),
    currentId: () => state.id,
    // 存檔與通知交給 Rust（跟選單同一條路），Rust 會回頭呼叫 setTheme
    choose: (id) => window.__TAURI_INTERNALS__.invoke('set_theme', { theme: id }),
  };

  const apply = () => setTheme(window.__PA_THEME ?? DEFAULT_THEME);
  if (document.head) apply();
  else document.addEventListener('DOMContentLoaded', apply, { once: true });
})();
