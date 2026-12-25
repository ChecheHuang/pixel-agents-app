// 語音辨識（Windows）：工坊內嵌的 WebView2 連微軟的語音服務會被拒絕（WebSocket 握手回 403，只會得到 network 錯誤），
// 所以改叫 Rust 在背景開 Edge 辨識（speech.rs），這裡包成跟瀏覽器一樣的介面放在 window.__paSpeechRecognition，
// voice-input.js、voice-field.js、page-view.js 優先用它，沒有才退回瀏覽器自己的。
// 只實作它們用到的部分：lang、interimResults、continuous、start／stop／abort、onresult／onerror／onend。
(() => {
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke || location.hostname !== '127.0.0.1' || !/Windows/.test(navigator.userAgent)) return;

  const EVENT_NAME = 'speech-event';
  // 還在聽的辨識，依 id 分派 Rust 送來的事件（舊的結束事件可能晚到，不能算到新的頭上）
  const live = new Map();
  let nextId = Date.now();
  let listening = null;
  const ensureListening = () => {
    listening ??= invoke('plugin:event|listen', {
      event: EVENT_NAME,
      target: { kind: 'Any' },
      handler: window.__TAURI_INTERNALS__.transformCallback((event) => live.get(event.payload.id)?.dispatch(event.payload)),
    });
    return listening;
  };

  class NativeSpeechRecognition {
    lang = 'zh-TW';
    interimResults = true;
    continuous = true;
    onresult = null;
    onerror = null;
    onend = null;
    #id = null;
    #isAborted = false;
    #isStarted = false;
    // 還沒收到 Rust 的開始回應就被停掉：等開始後立刻補送停止
    #pendingStop = null;

    start() {
      if (this.#id !== null) throw new Error('already started');
      this.#id = nextId++;
      live.set(this.#id, this);
      ensureListening()
        .then(() => invoke('speech_start', { id: this.#id, language: this.lang }))
        .then(() => {
          this.#isStarted = true;
          if (this.#pendingStop) this.#sendStop(this.#pendingStop.cancel);
        })
        .catch((error) => {
          this.#fire('onerror', { error: typeof error === 'string' ? error : 'service-not-allowed' });
          this.#finish();
        });
    }

    stop() {
      this.#requestStop({ cancel: false });
    }

    // 丟掉還沒送出的結果；不會再呼叫 onresult
    abort() {
      this.#isAborted = true;
      this.#requestStop({ cancel: true });
    }

    #requestStop({ cancel }) {
      if (this.#id === null) return;
      if (!this.#isStarted) {
        this.#pendingStop = { cancel: cancel || Boolean(this.#pendingStop?.cancel) };
        return;
      }
      this.#sendStop(cancel);
    }

    #sendStop(cancel) {
      invoke('speech_stop', { id: this.#id, cancel }).catch(() => this.#finish());
    }

    #fire(name, event) {
      try {
        this[name]?.(event);
      } catch (error) {
        console.error(`語音辨識 ${name} 處理失敗`, error);
      }
    }

    #finish() {
      if (this.#id === null || !live.has(this.#id)) return;
      live.delete(this.#id);
      this.#fire('onend', {});
    }

    dispatch({ kind, text, error }) {
      if (kind === 'end') return this.#finish();
      if (kind === 'error') return this.#fire('onerror', { error });
      if (this.#isAborted) return;
      const isFinal = kind === 'final';
      if (!isFinal && !this.interimResults) return;
      this.#fire('onresult', { resultIndex: 0, results: [Object.assign([{ transcript: text }], { isFinal })] });
    }
  }

  window.__paSpeechRecognition = NativeSpeechRecognition;
})();
