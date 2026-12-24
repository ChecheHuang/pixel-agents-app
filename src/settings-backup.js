// 整份設定匯出／匯入（設定「進階 → 整份設定」，列在 settings-integration.js）：換電腦或重灌時不用一個一個重勾。
// 備份檔是一個 JSON：介面的設定（localStorage）、Rust 那邊的開關與主題、自己取的資料夾名稱。
// 不含有金鑰的設定（LINE、手機通知、通道）：那些存在 Rust 的檔案裡，這裡本來就讀不到，換電腦要重設。
// 匯入後畫面上的勾選要重開設定面板才更新；有些（例如工具列、主題）要重開工坊才完整生效
// 測試：node --test src/settings-backup.test.js（純計算在最前面，Node 裡只匯出它們）
(() => {
  const APP_ID = 'pixel-agents-app';
  const FORMAT = 1;
  const STORAGE_PREFIXES = ['pixel-agents-app:', 'pa-', 'pixel-agents.'];
  // 快取、一次性的狀態：換一台電腦就不對了，不匯出
  // worktree-setup 是會執行的指令：拿到別人的設定檔匯入，不該連指令一起帶進來
  const STORAGE_SKIPPED = ['pixel-agents-app:worktree-setup', 'pixel-agents-app:live-weather-cache', 'pixel-agents-app:update-notified', 'pixel-agents-app:workspace', 'pixel-agents-app:settings-collapsed'];
  // ---- 純計算 ----
  const isBackedUpKey = (key) => STORAGE_PREFIXES.some((prefix) => key.startsWith(prefix)) && !STORAGE_SKIPPED.includes(key);
  const storageOf = (entries) => Object.fromEntries(entries.filter(([key]) => isBackedUpKey(key)));
  // 備份檔要是這個程式匯出的、格式看得懂，才往下套；不對就丟出給人看的原因
  const parseBackup = (text) => {
    const data = (() => {
      try {
        return JSON.parse(text);
      } catch {
        throw new Error('這不是 JSON 檔');
      }
    })();
    if (data?.app !== APP_ID) throw new Error('這不是工坊匯出的設定檔');
    if (data.format !== FORMAT) throw new Error(`看不懂這個格式（第 ${data.format} 版），可能是較新版工坊匯出的`);
    return { storage: data.storage ?? {}, backend: data.backend ?? {}, theme: data.theme ?? null, folderNames: data.folderNames ?? [], version: data.version ?? '?' };
  };
  const fileNameOf = (date) => `工坊設定-${date.toISOString().slice(0, 10)}.json`;
  // UTF-8 文字轉 base64（save_page_download 收 base64）；分段轉，終端機背景圖讓檔案有幾 MB 時一次展開會爆堆疊
  const BASE64_CHUNK = 0x8000;
  const base64Of = (text) => {
    const bytes = new TextEncoder().encode(text);
    const chunks = Array.from({ length: Math.ceil(bytes.length / BASE64_CHUNK) }, (_, index) => String.fromCharCode(...bytes.subarray(index * BASE64_CHUNK, (index + 1) * BASE64_CHUNK)));
    return btoa(chunks.join(''));
  };
  if (typeof module === 'object' && module.exports) {
    module.exports = { isBackedUpKey, storageOf, parseBackup, fileNameOf, base64Of, APP_ID, FORMAT };
    return;
  }

  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  // Rust 那邊的開關：讀的指令、寫的指令、寫的參數怎麼組
  const BACKEND_SETTINGS = [
    { key: 'htmlProactive', read: 'html_proactive', write: 'set_html_proactive', argsOf: (value) => ({ enabled: Boolean(value) }) },
    { key: 'advisorMode', read: 'advisor_mode', write: 'set_advisor_mode', argsOf: (value) => ({ enabled: Boolean(value) }) },
    { key: 'codingStyle', read: 'coding_style', write: 'set_coding_style', argsOf: (value) => ({ enabled: Boolean(value) }) },
    { key: 'ideBridge', read: 'ide_bridge_enabled', write: 'set_ide_bridge', argsOf: (value) => ({ enabled: Boolean(value) }) },
    { key: 'desktopConfirm', read: 'desktop_confirm_settings', write: 'set_desktop_confirm_settings', argsOf: (value) => value },
    { key: 'recordingAudio', read: 'recording_audio_settings', write: 'set_recording_audio_settings', argsOf: (value) => value },
  ];

  const app = () => window.__pixelAgentsApp;
  const ui = () => window.__paUi;
  const errorText = (error) => String(error?.message ?? error);

  // ---- 匯出 ----
  const readBackend = async () =>
    Object.fromEntries(await Promise.all(BACKEND_SETTINGS.map(async ({ key, read }) => [key, await invoke(read).catch(() => null)])));
  // 只記自己改過名的專案資料夾（名字跟資料夾本身一樣的不用記；💬 對話的資料夾是這台電腦的暫存資料夾，不記）
  const customFolderNames = () =>
    (app()?.launchDirectories?.() ?? [])
      .filter(({ name, path }) => name && name !== app().folderNameOf?.(path) && !window.__paIsChatFolder?.(path))
      .map(({ name, path }) => ({ path, name }));
  const exportSettings = async () => {
    const snapshot = {
      app: APP_ID,
      format: FORMAT,
      version: window.__PA_APP_VERSION ?? '?',
      exportedAt: new Date().toISOString(),
      storage: storageOf(Object.entries(localStorage)),
      backend: await readBackend(),
      theme: window.__PA_THEME ?? null,
      folderNames: customFolderNames(),
    };
    const json = JSON.stringify(snapshot, null, 2);
    const path = await invoke('save_page_download', { name: fileNameOf(new Date()), data: base64Of(json) });
    if (path) await ui().notice({ title: '已匯出設定', lines: [path, '不含 LINE、手機通知等有金鑰的設定，換電腦後要重設。'] });
  };

  // ---- 匯入 ----
  const applyStorage = (storage) =>
    Object.entries(storage)
      .filter(([key, value]) => isBackedUpKey(key) && typeof value === 'string')
      .forEach(([key, value]) => localStorage.setItem(key, value));
  // 每一項各自套，失敗的記下來最後一起說，不要一項壞了整個停住
  const applyBackend = async (backend) => {
    const results = await Promise.all(
      BACKEND_SETTINGS.filter(({ key }) => backend[key] != null).map(({ key, write, argsOf }) =>
        invoke(write, argsOf(backend[key])).then(
          () => null,
          (error) => `${key}：${errorText(error)}`,
        ),
      ),
    );
    return results.filter(Boolean);
  };
  // 資料夾名稱：只改這台電腦上也有的資料夾，依序改（server 一次處理一筆存檔）
  const applyFolderNames = async (folderNames) => {
    const known = new Set((app()?.launchDirectories?.() ?? []).map(({ path }) => path));
    return folderNames
      .filter(({ path, name }) => known.has(path) && typeof name === 'string')
      .reduce(async (pending, { path, name }) => {
        const failures = await pending;
        return app()
          .renameDirectory({ path, name })
          .then(
            () => failures,
            (error) => [...failures, `${name}：${errorText(error)}`],
          );
      }, Promise.resolve([]));
  };
  const importSettings = async () => {
    const text = await invoke('pick_settings_file');
    if (text == null) return;
    const backup = (() => {
      try {
        return parseBackup(text);
      } catch (error) {
        ui().notice({ title: '不能匯入', lines: [errorText(error)] });
        return null;
      }
    })();
    if (!backup) return;
    const isOk = await ui().confirm({
      title: '要套用這份設定嗎？',
      lines: [`從工坊 ${backup.version} 匯出：介面設定 ${Object.keys(backup.storage).length} 項、自訂資料夾名稱 ${backup.folderNames.length} 個。`, '目前的設定會被蓋掉（沒列在備份裡的維持不變）。'],
      okText: '套用',
      cancelText: '取消',
    });
    if (!isOk) return;
    applyStorage(backup.storage);
    const failures = [...(await applyBackend(backup.backend)), ...(backup.theme ? await invoke('set_theme', { theme: backup.theme }).then(() => [], (error) => [`主題：${errorText(error)}`]) : []), ...(await applyFolderNames(backup.folderNames))];
    await ui().notice({
      title: failures.length ? '設定已套用，但有幾項失敗' : '設定已套用',
      lines: [...failures, '重開工坊後全部生效。'],
    });
  };

  window.__paSettingsBackup = Object.freeze({ exportSettings, importSettings });
})();
