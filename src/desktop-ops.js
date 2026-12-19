// Claude Desktop 指揮 session 時，小程式這邊的入口（pixel-agents-mcp 經由 src/desktop_ops.rs 呼叫）：
// - confirm：會動手的操作（送字給 agent、開新 agent）先在這裡跳確認，使用者按「允許」才回 true；逾時或關掉都算拒絕。
//   請求有 grantLabel 時多一顆「允許，本 session 此網域不再問」，按了回 'session'（記住的事在 MCP 那邊做，這裡只回答案）；
//   請求有 timeoutMs 時用它當等待時間（長腳本要讓人讀完）
//   請求有 vetoMs 時不跳確認視窗，改在右上角跳 toast：倒數結束沒按「拒絕」就算允許（桌面工具用）
// - preview：桌面截圖完成後在右上角跳縮圖（點圖放大）；lightbox：把一張圖放大顯示（終端機點圖片路徑也用它）
// - banner：桌面操作執行期間的「正在操作你的電腦，按 Esc 兩下中止」提示（傳 null 拿掉）
//   每個請求有 id：系統通知上的「允許／拒絕」按鈕（notify.rs）用 answer({ id }) 答同一個請求，答到的才算
// - log／entries／onChange：遙控紀錄。每一次確認（在這裡、在通知、在 Claude Desktop 對話裡）都記下來，
//   給收件匣的「Desktop 做了什麼」分頁看；紀錄存在工坊這邊，Desktop 改不到
// - projects：「+」選單裡的專案資料夾 [{ name, path }]
// - nameAgent：新開的 agent 取名
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const MODAL_ID = 'pa-desktop-confirm';
  // 預設比 Rust 那邊等的 40 秒短一點，讓逾時的拒絕由頁面先收掉視窗
  const DEFAULT_CONFIRM_MS = 38000;

  const app = () => window.__pixelAgentsApp;

  const css = `
    #${MODAL_ID} { position: fixed; inset: 0; z-index: 3000; display: flex; align-items: center; justify-content: center; background: #0009; }
    #${MODAL_ID} .pa-dc-box {
      width: min(820px, 94vw); max-height: 88vh; display: flex; flex-direction: column; gap: 10px; padding: 16px 18px; box-sizing: border-box;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font: 16px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif;
    }
    #${MODAL_ID} .pa-dc-title { font-weight: 700; font-size: 18px; }
    /* 長腳本在這個區塊裡捲動；等寬字、自動換行，才不用左右拖 */
    #${MODAL_ID} .pa-dc-detail { white-space: pre-wrap; overflow: auto; overflow-wrap: anywhere; flex: 1 1 auto; min-height: 80px; padding: 10px; background: var(--color-bg-dark, #181828); border: 1px solid var(--color-border, #4a4a6a); font: 15px/1.5 Consolas, "Microsoft JhengHei", monospace; user-select: text; }
    #${MODAL_ID} .pa-dc-hint { font-size: 14px; color: var(--color-text-muted, #ffffff80); }
    #${MODAL_ID} .pa-dc-actions { display: flex; flex-wrap: wrap; gap: 8px; justify-content: flex-end; }
    #${MODAL_ID} button { cursor: pointer; padding: 8px 18px; border: 0; color: #fff; font: inherit; font-weight: 600; background: var(--color-btn-bg, #3a3a52); }
    #${MODAL_ID} button.pa-dc-allow { background: var(--color-accent, #5b4bd5); }
    #${MODAL_ID} button.pa-dc-grant { background: var(--color-btn-bg, #3a3a52); border: 1px solid var(--color-accent, #5b4bd5); }
  `;

  // 桌面工具（截圖、點擊、打字…）的提醒：右上角 toast，倒數期間可以按「拒絕」，沒按就照做
  const TOAST_ID = 'pa-desktop-toast';
  const toastCss = `
    #${TOAST_ID} {
      position: fixed; top: 16px; right: 16px; z-index: 3100; width: min(380px, 92vw); box-sizing: border-box; overflow: hidden;
      display: flex; flex-direction: column; gap: 6px; padding: 12px 14px;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-accent, #5b4bd5); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font: 14px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif;
    }
    #${TOAST_ID} .pa-dt-title { font-weight: 700; font-size: 15px; }
    /* 步驟很多時只露前幾行；完整內容事後在收件匣「Desktop 做了什麼」看 */
    #${TOAST_ID} .pa-dt-detail { white-space: pre-wrap; overflow-wrap: anywhere; display: -webkit-box; -webkit-line-clamp: 6; -webkit-box-orient: vertical; overflow: hidden; color: var(--color-text-muted, #ffffffb0); }
    #${TOAST_ID} .pa-dt-row { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
    #${TOAST_ID} .pa-dt-hint { font-size: 13px; color: var(--color-text-muted, #ffffff80); }
    #${TOAST_ID} button { cursor: pointer; padding: 6px 16px; border: 0; color: #fff; font: inherit; font-weight: 600; background: #c0392b; }
    #${TOAST_ID} .pa-dt-stepper { display: flex; align-items: center; gap: 4px; }
    #${TOAST_ID} .pa-dt-stepper button { padding: 2px 9px; background: var(--color-btn-bg, #3a3a52); }
    #${TOAST_ID} .pa-dt-bar { position: absolute; left: 0; bottom: 0; height: 3px; width: 100%; background: var(--color-accent, #5b4bd5); transform-origin: left; }
  `;

  // 截圖縮圖提醒：截完才跳（看得到 agent 實際看到什麼）；點縮圖放大，點空白或 Esc 關掉
  const PREVIEW_ID = 'pa-desktop-preview';
  const LIGHTBOX_ID = 'pa-desktop-lightbox';
  const PREVIEW_SHOW_MS = 10000;
  const previewCss = `
    #${PREVIEW_ID} {
      position: fixed; top: 16px; right: 16px; z-index: 3100; width: min(380px, 92vw); box-sizing: border-box;
      display: flex; flex-direction: column; gap: 6px; padding: 10px 12px;
      background: var(--color-bg, #1e1e2e); color: var(--color-text, #ffffffe6);
      border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font: 14px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif;
    }
    #${PREVIEW_ID} .pa-dp-head { display: flex; justify-content: space-between; align-items: center; gap: 8px; font-weight: 700; }
    #${PREVIEW_ID} .pa-dp-close { cursor: pointer; border: 0; background: none; color: inherit; font: inherit; padding: 0 4px; }
    #${PREVIEW_ID} img { width: 100%; max-height: 240px; object-fit: contain; background: #000; cursor: zoom-in; }
    #${PREVIEW_ID} .pa-dp-path { font-size: 12px; color: var(--color-text-muted, #ffffff80); overflow-wrap: anywhere; user-select: text; }
    #${LIGHTBOX_ID} { position: fixed; inset: 0; z-index: 3200; display: flex; align-items: center; justify-content: center; background: #000c; cursor: zoom-out; }
    #${LIGHTBOX_ID} img { max-width: 96vw; max-height: 96vh; object-fit: contain; }
  `;

  const openLightbox = (src) => {
    document.getElementById(LIGHTBOX_ID)?.remove();
    const box = Object.assign(document.createElement('div'), { id: LIGHTBOX_ID });
    box.append(Object.assign(document.createElement('img'), { src }));
    const close = () => {
      box.remove();
      document.removeEventListener('keydown', onKey, true);
    };
    const onKey = (event) => event.key === 'Escape' && close();
    box.addEventListener('click', close);
    document.addEventListener('keydown', onKey, true);
    document.body.append(box);
  };

  // 同時只留一張：新的截圖直接換掉舊的
  const preview = ({ title, path, dataUrl }) => {
    document.getElementById(PREVIEW_ID)?.remove();
    const card = Object.assign(document.createElement('div'), { id: PREVIEW_ID });
    const close = Object.assign(document.createElement('button'), { type: 'button', className: 'pa-dp-close', textContent: '✕', title: '關閉' });
    const head = Object.assign(document.createElement('div'), { className: 'pa-dp-head' });
    head.append(Object.assign(document.createElement('span'), { textContent: title }), close);
    const image = Object.assign(document.createElement('img'), { src: dataUrl, alt: title });
    card.append(head, image, Object.assign(document.createElement('div'), { className: 'pa-dp-path', textContent: path }));
    let timer = setTimeout(() => card.remove(), PREVIEW_SHOW_MS);
    // 滑鼠停在上面時不要消失，移開後再給一段時間
    card.addEventListener('mouseenter', () => clearTimeout(timer));
    card.addEventListener('mouseleave', () => {
      timer = setTimeout(() => card.remove(), PREVIEW_SHOW_MS);
    });
    close.addEventListener('click', () => card.remove());
    image.addEventListener('click', () => openLightbox(dataUrl));
    document.body.append(card);
    return true;
  };

  // 執行桌面操作的期間顯示「正在操作你的電腦」：讓人知道現在是 agent 在動滑鼠，以及怎麼叫停
  const BANNER_ID = 'pa-desktop-banner';
  const bannerCss = `
    #${BANNER_ID} {
      position: fixed; top: 16px; right: 16px; z-index: 3050; max-width: min(380px, 92vw); box-sizing: border-box; padding: 10px 14px;
      background: #3a1d1d; color: #fff; border: 2px solid #e5484d; box-shadow: 4px 4px 0 var(--color-shadow, #0008);
      font: 700 14px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif; pointer-events: none;
    }
  `;
  const banner = (text) => {
    document.getElementById(BANNER_ID)?.remove();
    if (!text) return true;
    document.body.append(Object.assign(document.createElement('div'), { id: BANNER_ID, textContent: text }));
    return true;
  };

  const MAX_LOG = 100;
  const history = { entries: [], listeners: new Set() };
  const log = ({ title, detail, isAllowed, place, images }) => {
    history.entries = [{ at: Date.now(), title: String(title), detail: String(detail), isAllowed: Boolean(isAllowed), place, images: Array.isArray(images) ? images : [] }, ...history.entries].slice(0, MAX_LOG);
    history.listeners.forEach((listener) => listener());
    return true;
  };
  const clearLog = () => {
    history.entries = [];
    history.listeners.forEach((listener) => listener());
  };
  const entries = () => history.entries;
  const onChange = (listener) => history.listeners.add(listener);

  // 通知按鈕先答、但頁面上的視窗還在排隊的：記著，輪到它時直接用這個答案
  const earlyAnswers = new Map();
  const current = { id: null, finish: null };
  const answer = ({ id, isAllowed }) => {
    if (current.id === id) return current.finish({ answer: Boolean(isAllowed), place: 'notify' });
    earlyAnswers.set(id, Boolean(isAllowed));
  };

  // 倒數秒數可以在 toast 上調：範圍跟 src/mcp_bridge.rs 的 MIN_VETO_SECS／MAX_VETO_SECS 一致
  const MIN_VETO_SECS = 1;
  const MAX_VETO_SECS = 30;
  const clampSecs = (secs) => Math.min(MAX_VETO_SECS, Math.max(MIN_VETO_SECS, secs));
  // 存進設定檔，之後每一次提醒都用這個秒數；失敗只影響「記住」，這次的倒數照樣用新秒數
  const saveVetoSecs = async (vetoSecs) => {
    const invoke = window.__TAURI_INTERNALS__?.invoke;
    if (!invoke) return;
    const saved = await invoke('desktop_confirm_settings');
    if (saved.vetoSecs === vetoSecs) return;
    await invoke('set_desktop_confirm_settings', { notify: saved.notify, inDesktop: saved.inDesktop, sendToast: saved.sendToast, vetoSecs, desktopEnabled: saved.desktopEnabled });
  };

  // 同一時間只跳一個確認；後面來的排隊（Desktop 連續呼叫時不會疊出一堆視窗）
  let queue = Promise.resolve();
  const toastOnce = ({ id, title, detail, vetoMs }) =>
    new Promise((resolve) => {
      const toast = Object.assign(document.createElement('div'), { id: TOAST_ID });
      const heading = Object.assign(document.createElement('div'), { className: 'pa-dt-title', textContent: title });
      const body = Object.assign(document.createElement('div'), { className: 'pa-dt-detail', textContent: detail });
      const hint = Object.assign(document.createElement('div'), { className: 'pa-dt-hint' });
      const less = Object.assign(document.createElement('button'), { type: 'button', textContent: '−', title: '倒數少 1 秒（之後每次提醒都用這個秒數）' });
      const more = Object.assign(document.createElement('button'), { type: 'button', textContent: '＋', title: '倒數多 1 秒（之後每次提醒都用這個秒數）' });
      const stepper = Object.assign(document.createElement('div'), { className: 'pa-dt-stepper' });
      stepper.append(less, hint, more);
      const reject = Object.assign(document.createElement('button'), { type: 'button', textContent: '拒絕' });
      const bar = Object.assign(document.createElement('div'), { className: 'pa-dt-bar' });
      const row = Object.assign(document.createElement('div'), { className: 'pa-dt-row' });
      row.append(stepper, reject);
      toast.append(heading, body, row, bar);
      const finish = ({ answer: isAllowed, place }) => {
        clearTimeout(timer);
        toast.remove();
        Object.assign(current, { id: null, finish: null });
        log({ title, detail, isAllowed, place });
        resolve(isAllowed);
      };
      Object.assign(current, { id, finish });
      let timer = null;
      // 開始（或按 −／＋ 後重新開始）倒數：倒數條從滿到空，剛好對上自動執行的時間
      const startCountdown = (secs) => {
        clearTimeout(timer);
        hint.textContent = `${secs} 秒後自動執行`;
        timer = setTimeout(() => finish({ answer: true, place: 'toast' }), secs * 1000);
        bar.getAnimations().forEach((animation) => animation.cancel());
        bar.animate([{ transform: 'scaleX(1)' }, { transform: 'scaleX(0)' }], { duration: secs * 1000, easing: 'linear', fill: 'forwards' });
      };
      const state = { secs: clampSecs(Math.round(vetoMs / 1000)) };
      const adjust = (step) => {
        const secs = clampSecs(state.secs + step);
        if (secs === state.secs) return;
        state.secs = secs;
        startCountdown(secs);
        saveVetoSecs(secs).catch((error) => console.warn('記不住倒數秒數', error));
      };
      less.addEventListener('click', () => adjust(-1));
      more.addEventListener('click', () => adjust(1));
      reject.addEventListener('click', () => finish({ answer: false, place: 'toast' }));
      document.body.append(toast);
      startCountdown(state.secs);
    });

  const confirmOnce = ({ id, title, detail, grantLabel, timeoutMs, vetoMs }) =>
    new Promise((resolve) => {
      if (earlyAnswers.has(id)) {
        const early = earlyAnswers.get(id);
        earlyAnswers.delete(id);
        log({ title, detail, isAllowed: early, place: 'notify' });
        return resolve(early);
      }
      if (vetoMs) return resolve(toastOnce({ id, title, detail, vetoMs }));
      const overlay = Object.assign(document.createElement('div'), { id: MODAL_ID });
      const box = Object.assign(document.createElement('div'), { className: 'pa-dc-box' });
      const heading = Object.assign(document.createElement('div'), { className: 'pa-dc-title', textContent: title });
      const body = Object.assign(document.createElement('div'), { className: 'pa-dc-detail', textContent: detail });
      const hint = Object.assign(document.createElement('div'), { className: 'pa-dc-hint', textContent: '來自其他 Claude（Claude Desktop 或別的 agent）的請求，標題寫的是來源；不確定就按「拒絕」。' });
      const deny = Object.assign(document.createElement('button'), { type: 'button', textContent: '拒絕' });
      const allow = Object.assign(document.createElement('button'), { type: 'button', className: 'pa-dc-allow', textContent: '允許' });
      const actions = Object.assign(document.createElement('div'), { className: 'pa-dc-actions' });
      const grant = grantLabel ? Object.assign(document.createElement('button'), { type: 'button', className: 'pa-dc-grant', textContent: grantLabel }) : null;
      actions.append(...[deny, grant, allow].filter(Boolean));
      box.append(heading, body, hint, actions);
      overlay.append(box);
      const finish = ({ answer: isAllowed, place }) => {
        clearTimeout(timer);
        overlay.remove();
        Object.assign(current, { id: null, finish: null });
        log({ title, detail, isAllowed, place });
        resolve(isAllowed);
      };
      Object.assign(current, { id, finish });
      const timer = setTimeout(() => finish({ answer: false, place: 'timeout' }), timeoutMs ?? DEFAULT_CONFIRM_MS);
      deny.addEventListener('click', () => finish({ answer: false, place: 'app' }));
      allow.addEventListener('click', () => finish({ answer: true, place: 'app' }));
      grant?.addEventListener('click', () => finish({ answer: 'session', place: 'app' }));
      document.body.append(overlay);
      // 視窗自己跳出來時不搶鍵盤焦點：使用者可能正在終端機打字，焦點被搶走打的字會消失，還可能一個 Enter 就按到「拒絕」。
      // 沒有任何東西有焦點（例如剛開程式）才預設停在「拒絕」
      if (!document.activeElement || document.activeElement === document.body) deny.focus();
    });

  const confirm = (request) => {
    const answer = queue.then(() => confirmOnce(request));
    queue = answer.then(
      () => undefined,
      () => undefined,
    );
    return answer;
  };

  const projects = () => (app().launchDirectories?.() ?? []).map(({ name, path }) => ({ name, path }));

  const nameAgent = ({ agentId, name }) => {
    app().setAgentName?.({ agentId, name });
    return true;
  };

  const currentId = () => current.id;
  window.__paDesktop = { confirm, answer, currentId, log, clearLog, entries, onChange, projects, nameAgent, preview, lightbox: openLightbox, banner };

  const start = () => {
    const style = document.createElement('style');
    style.textContent = css + toastCss + previewCss + bannerCss;
    document.head.append(style);
  };
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
