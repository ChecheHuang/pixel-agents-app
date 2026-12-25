// 輸入框旁邊的麥克風：給小程式自己畫的輸入框共用（📄 彈窗、網址列、頁面檢視的對話列…）。
// window.__paVoiceField.withMic(input) 回傳一列「輸入框＋🎤」；按 🎤 開始說話（瀏覽器內建的語音辨識，中文），
// 說完轉成文字接在輸入框後面，焦點留在輸入框，可以直接修改、按 Enter。不支援語音辨識的環境就只回輸入框本身。
// 自己畫了麥克風按鈕的（page-view.js 的對話列）用 attach 登記同一套；voice-input.js 的「按住說話鍵」靠 fieldOf 判斷
// 游標在不在這些輸入框裡：在就對它說話，不在才貼進終端機。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const MIC_CLASS = 'pa-vf-mic';
  const ROW_CLASS = 'pa-vf-row';
  const RECOGNITION = window.__paSpeechRecognition ?? window.SpeechRecognition ?? window.webkitSpeechRecognition ?? null;

  const css = `
    .${ROW_CLASS} { display: flex; gap: 4px; align-items: stretch; flex: 1; min-width: 0; }
    .${ROW_CLASS} > :first-child { flex: 1; min-width: 0; }
    .${MIC_CLASS} {
      flex: none; width: 32px; height: 28px; align-self: flex-start; cursor: pointer; border: 1px solid var(--color-border, #4a4a6a); padding: 0;
      background: var(--color-btn-bg, #2a2a3e); color: inherit; font-size: 15px;
    }
    .${MIC_CLASS}:hover { background: var(--color-panel-hover, #3a3a52); }
    .${MIC_CLASS}[aria-pressed="true"] { background: #c4352f; color: #fff; }
  `;

  const ensureStyle = () => {
    if (document.getElementById('pa-voice-field-style')) return;
    const style = Object.assign(document.createElement('style'), { id: 'pa-voice-field-style', textContent: css });
    document.head.append(style);
  };

  // 輸入框 → { input, button, onError }；按住說話鍵靠它找出游標所在的輸入框
  const fields = new WeakMap();
  const fieldOf = (element) => (element ? fields.get(element) ?? null : null);

  // 同一時間只收一個麥克風：開新的會先停掉舊的。before 是開始說話前輸入框裡的字，取消時要還原
  const active = { recognition: null, button: null, input: null, before: '' };
  const release = () => {
    active.button?.setAttribute('aria-pressed', 'false');
    Object.assign(active, { recognition: null, button: null, input: null, before: '' });
  };
  const stop = () => {
    active.recognition?.stop();
    release();
  };
  // 丟掉這次說的（abort 不會再送結果回來），輸入框還原成開始前的字
  const cancel = () => {
    const { recognition, input, before } = active;
    recognition?.abort();
    release();
    if (!input) return;
    input.value = before;
    input.dispatchEvent(new Event('input', { bubbles: true }));
  };

  // isHold：按住說話時要一直聽到放開，不能像點一下那樣停頓一下就自己結束
  const start = ({ input, button, onError, isHold = false }) => {
    if (!RECOGNITION) return;
    stop();
    // 終端機那套（voice-input.js）也停掉，免得兩邊同時在聽
    window.__paVoice?.stop?.();
    const before = input.value;
    const base = before ? `${before} ` : '';
    const recognition = new RECOGNITION();
    recognition.lang = 'zh-TW';
    recognition.interimResults = true;
    recognition.continuous = isHold;
    recognition.onresult = (event) => {
      input.value = base + [...event.results].map((result) => result[0].transcript).join('');
      input.dispatchEvent(new Event('input', { bubbles: true }));
    };
    recognition.onerror = (event) => {
      // aborted：自己取消的，不算錯誤
      if (event.error !== 'aborted') onError(`語音輸入失敗：${event.error}${window.__paVoice?.errorHint(event.error) ?? ''}`);
    };
    recognition.onend = () => {
      if (active.recognition === recognition) release();
    };
    Object.assign(active, { recognition, button, input, before });
    button.setAttribute('aria-pressed', 'true');
    try {
      recognition.start();
      input.focus();
    } catch (error) {
      release();
      onError(`語音輸入無法開始：${error.message ?? error}`);
    }
  };

  // 自己畫了麥克風按鈕的輸入框用：登記起來，按鈕點一下開始／停止
  const attach = ({ input, button, onError = (message) => (button.title = message) }) => {
    const field = { input, button, onError };
    fields.set(input, field);
    button.addEventListener('click', () => (active.button === button ? stop() : start(field)));
  };

  const withMic = (input) => {
    if (!RECOGNITION) return input;
    ensureStyle();
    const button = Object.assign(document.createElement('button'), { type: 'button', className: MIC_CLASS, textContent: '🎤', title: '語音輸入（說完會自動轉成文字）' });
    // 按下去不要讓輸入框失去焦點
    button.addEventListener('mousedown', (event) => event.preventDefault());
    attach({ input, button });
    const row = Object.assign(document.createElement('div'), { className: ROW_CLASS });
    row.append(input, button);
    return row;
  };

  window.__paVoiceField = { withMic, attach, fieldOf, start, stop, cancel };
})();
