// 輸入框旁邊的麥克風：給小程式自己畫的輸入框共用（📄 彈窗、網址列…）。
// window.__paVoiceField.withMic(input) 回傳一列「輸入框＋🎤」；按 🎤 開始說話（瀏覽器內建的語音辨識，中文），
// 說完轉成文字接在輸入框後面，焦點留在輸入框，可以直接修改、按 Enter。不支援語音辨識的環境就只回輸入框本身。
// 對話列（browser-select.js、page-view.js）有自己的麥克風，那兩處不用這個。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const MIC_CLASS = 'pa-vf-mic';
  const ROW_CLASS = 'pa-vf-row';
  const RECOGNITION = window.SpeechRecognition ?? window.webkitSpeechRecognition ?? null;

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

  // 同一時間只收一個麥克風：開新的會先停掉舊的
  const active = { recognition: null, button: null };
  const stop = () => {
    active.recognition?.stop();
    active.button?.setAttribute('aria-pressed', 'false');
    Object.assign(active, { recognition: null, button: null });
  };

  const toggle = ({ input, button }) => {
    if (active.button === button) return stop();
    stop();
    const base = input.value ? `${input.value} ` : '';
    const recognition = new RECOGNITION();
    recognition.lang = 'zh-TW';
    recognition.interimResults = true;
    recognition.continuous = false;
    recognition.onresult = (event) => {
      input.value = base + [...event.results].map((result) => result[0].transcript).join('');
      input.dispatchEvent(new Event('input', { bubbles: true }));
    };
    recognition.onerror = (event) => {
      button.title = `語音輸入失敗：${event.error}`;
    };
    recognition.onend = () => {
      if (active.recognition === recognition) stop();
    };
    Object.assign(active, { recognition, button });
    button.setAttribute('aria-pressed', 'true');
    try {
      recognition.start();
      input.focus();
    } catch {
      stop();
    }
  };

  const withMic = (input) => {
    if (!RECOGNITION) return input;
    ensureStyle();
    const button = Object.assign(document.createElement('button'), { type: 'button', className: MIC_CLASS, textContent: '🎤', title: '語音輸入（說完會自動轉成文字）' });
    // 按下去不要讓輸入框失去焦點
    button.addEventListener('mousedown', (event) => event.preventDefault());
    button.addEventListener('click', () => toggle({ input, button }));
    const row = Object.assign(document.createElement('div'), { className: ROW_CLASS });
    row.append(input, button);
    return row;
  };

  window.__paVoiceField = { withMic, stop };
})();
