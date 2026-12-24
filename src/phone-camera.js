// 手機即時取景（Rust 在 src/lan.rs、src/lan_camera.rs；手機那邊在 src/lan-page.html）：
// - 手機（https 頁）把相機畫面用 WebRTC 直接傳來，這裡在主視窗右下角開一個小窗即時顯示；Rust 只轉送連線資訊（SDP），影像不經過 Rust
// - Claude 的 MCP 工具 phone_camera_snapshot 是向工坊要畫面：Rust 呼叫 __paPhoneCam.snapshot()，從小窗正在播的影片擷取一張
// - 取景中一直留著最近 30 秒（只在記憶體，見 phone-clip.js）；MCP 工具 phone_camera_clip 要一段時，__paPhoneCam.clip() 排成連拍拼圖
// - 小窗只在取景時才存在；使用者按「停止」立刻斷線並丟掉留著的畫面，Claude 就拿不到，也能看到 Claude 每次拿走的是哪一張、哪一段
// - 沒取景時沒有計時器、沒有 DOM，常駐成本只有這支腳本本身
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const PANEL_ID = 'pa-phonecam';
  const STYLE_ID = 'pa-phonecam-style';
  // 區網內不需要 STUN；候選位址（ICE）通常幾十毫秒內就收集完，最多等這麼久就送出去
  const ICE_GATHER_MAX_MS = 2000;
  const SNAPSHOT_JPEG_QUALITY = 0.9;
  const PANEL_Z_INDEX = 1400;
  // 拖曳時小窗離視窗邊緣至少留這麼多，才不會拖到看不見、拉不回來
  const EDGE_MARGIN_PX = 8;

  // 給過 Claude 的那一段多留這麼久：它看完圖再回來細看時，畫面可能已經超過 30 秒了
  const HELD_MS = 120_000;
  const { KEEP_MS, DEFAULT_CELLS, MAX_CELLS, keepRecent, framesBetween, pickFrames, parseClock, clockLabel, describeClip, record, composeSheet } = window.__paPhoneClip;
  const KEEP_SECONDS = KEEP_MS / 1000;

  // tape：這次取景留著的畫面（{ frames, held, heldUntil, stopper }）；停止就整個丟掉
  const live = { pc: null, video: null, note: null, status: null, tape: null };
  // 使用者拖過的位置；之後每次取景都放回這裡（只存在這個視窗的記憶體，重開 app 回到右下角）
  let draggedPosition = null;

  const make = (tag, props = {}) => Object.assign(document.createElement(tag), props);
  const errorText = (error) => String(error?.message ?? error);

  const installStyle = () => {
    if (document.getElementById(STYLE_ID)) return;
    document.head.append(
      make('style', {
        id: STYLE_ID,
        textContent: `
          #${PANEL_ID} {
            position: fixed; right: 16px; bottom: 80px; z-index: ${PANEL_Z_INDEX}; box-sizing: border-box; display: flex; flex-direction: column; gap: 6px;
            width: 260px; max-width: calc(100vw - 32px); padding: 8px; color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e);
            border: 2px solid var(--color-border, #4a4a6a); box-shadow: 4px 4px 0 var(--color-shadow, #0008); font-size: 13px;
          }
          #${PANEL_ID}, #${PANEL_ID} * { font-family: var(--pa-font, sans-serif); box-sizing: border-box; }
          #${PANEL_ID} .pa-phonecam-head { display: flex; align-items: center; gap: 6px; cursor: grab; touch-action: none; user-select: none; }
          #${PANEL_ID} .pa-phonecam-head[data-dragging="true"] { cursor: grabbing; }
          #${PANEL_ID} .pa-phonecam-title { flex: 1; min-width: 0; font-weight: 700; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
          #${PANEL_ID} button { flex: none; min-width: 28px; height: 26px; padding: 0 8px; cursor: pointer; color: inherit; background: #ffffff14; border: 1px solid var(--color-border, #4a4a6a); font: inherit; }
          #${PANEL_ID} button:hover { background: #ffffff26; }
          #${PANEL_ID} button.pa-phonecam-stop { background: #8a2a2a; border-color: #c04040; color: #fff; }
          #${PANEL_ID} video { width: 100%; max-height: 52vh; background: #000; object-fit: contain; }
          #${PANEL_ID}[data-collapsed="true"] video { display: none; }
          #${PANEL_ID} .pa-phonecam-line { min-height: 1.3em; color: var(--color-text-muted, #ffffff99); overflow-wrap: anywhere; }
        `,
      }),
    );
  };

  // 把小窗放到 left/top（夾在視窗範圍內）。第一次放置時從預設的右下角錨點改成左上角錨點，之後都用這組座標
  const placePanel = ({ panel, left, top }) => {
    const maxLeft = Math.max(EDGE_MARGIN_PX, window.innerWidth - panel.offsetWidth - EDGE_MARGIN_PX);
    const maxTop = Math.max(EDGE_MARGIN_PX, window.innerHeight - panel.offsetHeight - EDGE_MARGIN_PX);
    draggedPosition = {
      left: Math.min(Math.max(EDGE_MARGIN_PX, left), maxLeft),
      top: Math.min(Math.max(EDGE_MARGIN_PX, top), maxTop),
    };
    Object.assign(panel.style, { left: `${draggedPosition.left}px`, top: `${draggedPosition.top}px`, right: 'auto', bottom: 'auto' });
  };

  // 視窗縮小、畫面載入或收起／展開讓小窗高度變了，拖過的小窗可能超出視窗：重新夾回來。沒拖過的用預設錨點，不用管
  const keepPanelInView = () => {
    const panel = document.getElementById(PANEL_ID);
    if (panel && draggedPosition) placePanel({ panel, ...draggedPosition });
  };

  const enableDragging = ({ panel, handle }) => {
    handle.addEventListener('pointerdown', (event) => {
      if (event.button !== 0 || event.target.closest('button')) return;
      const rect = panel.getBoundingClientRect();
      const grabOffset = { x: event.clientX - rect.left, y: event.clientY - rect.top };
      handle.setPointerCapture(event.pointerId);
      handle.dataset.dragging = 'true';
      const move = (moveEvent) => placePanel({ panel, left: moveEvent.clientX - grabOffset.x, top: moveEvent.clientY - grabOffset.y });
      const end = () => {
        delete handle.dataset.dragging;
        handle.removeEventListener('pointermove', move);
        handle.removeEventListener('pointerup', end);
        handle.removeEventListener('pointercancel', end);
      };
      handle.addEventListener('pointermove', move);
      handle.addEventListener('pointerup', end);
      handle.addEventListener('pointercancel', end);
    });
  };

  const setStatus = (text) => live.status && (live.status.textContent = text);
  const setNote = (text) => live.note && (live.note.textContent = text);

  const buildPanel = () => {
    installStyle();
    const video = make('video', { autoplay: true, muted: true, playsInline: true });
    const status = make('div', { className: 'pa-phonecam-line', textContent: '連線中…' });
    const note = make('div', { className: 'pa-phonecam-line' });
    const collapse = make('button', { type: 'button', textContent: '－', title: '收起畫面（仍在取景）' });
    const stopButton = make('button', { type: 'button', className: 'pa-phonecam-stop', textContent: '停止', title: '立刻中斷並丟掉留著的畫面，Claude 就拿不到' });
    const head = make('div', { className: 'pa-phonecam-head' });
    head.append(make('div', { className: 'pa-phonecam-title', textContent: '📷 手機取景（Claude 看得到這個畫面）' }), collapse, stopButton);
    const panel = make('div', { id: PANEL_ID });
    panel.append(head, video, status, note);
    document.body.append(panel);
    enableDragging({ panel, handle: head });
    if (draggedPosition) placePanel({ panel, ...draggedPosition });
    // 換鏡頭後畫面長寬比可能變了，小窗高度跟著變：重新夾回視窗內
    video.addEventListener('loadedmetadata', keepPanelInView);
    video.addEventListener('resize', keepPanelInView);
    window.addEventListener('resize', keepPanelInView);
    collapse.addEventListener('click', () => {
      const isCollapsed = panel.dataset.collapsed === 'true';
      panel.dataset.collapsed = String(!isCollapsed);
      collapse.textContent = isCollapsed ? '－' : '＋';
      keepPanelInView();
    });
    stopButton.addEventListener('click', () => stop());
    Object.assign(live, { video, status, note });
  };

  const teardown = () => {
    // 先清掉 live.pc 再關：關閉引發的狀態事件看到 live.pc 已經不是自己，就不會又回頭呼叫 stop
    const { pc, tape } = live;
    live.pc = null;
    tape?.stopper.abort();
    pc?.close();
    window.removeEventListener('resize', keepPanelInView);
    document.getElementById(PANEL_ID)?.remove();
    Object.assign(live, { pc: null, video: null, note: null, status: null, tape: null });
  };

  const startTape = ({ video, track }) => {
    live.tape?.stopper.abort();
    const tape = { frames: [], held: [], heldUntil: 0, stopper: new AbortController() };
    live.tape = tape;
    const onFrame = (frame) => {
      tape.frames = keepRecent({ frames: [...tape.frames, frame], now: frame.at });
      if (tape.held.length && frame.at > tape.heldUntil) tape.held = [];
    };
    record({ video, track, signal: tape.stopper.signal, onFrame }).catch((error) => setNote(`⚠️ 留不住最近的畫面，Claude 只能看當下的一張：${errorText(error)}`));
  };

  // 停止取景：收掉連線與小窗。使用者在小窗按停止時也通知 Rust，手機那邊才會收掉相機；手機自己停止時不用再通知回去
  const stop = ({ isFromPhone = false } = {}) => {
    teardown();
    if (!isFromPhone) invoke('phone_camera_ended').catch((error) => console.warn('通知手機停止取景失敗：', error));
    return true;
  };

  const waitIceComplete = (pc) =>
    new Promise((resolve) => {
      if (pc.iceGatheringState === 'complete') return resolve();
      const finish = () => {
        clearTimeout(timer);
        pc.removeEventListener('icegatheringstatechange', onChange);
        resolve();
      };
      const onChange = () => pc.iceGatheringState === 'complete' && finish();
      const timer = setTimeout(finish, ICE_GATHER_MAX_MS);
      pc.addEventListener('icegatheringstatechange', onChange);
    });

  const STATE_TEXT = { connected: `✅ 即時顯示中，留著最近 ${KEEP_SECONDS} 秒`, disconnected: '⚠️ 連線不穩…' };

  // 接下手機的 offer：建立連線、回 answer。連線建立後影片直接從手機傳進 <video>
  const receive = async ({ session, sdp }) => {
    buildPanel();
    const pc = new RTCPeerConnection({ iceServers: [] });
    live.pc = pc;
    pc.addEventListener('track', (event) => {
      if (live.pc !== pc || !live.video) return;
      live.video.srcObject = event.streams[0] ?? new MediaStream([event.track]);
      startTape({ video: live.video, track: event.track });
    });
    // 連線真的斷了（手機關網頁、斷網、相機被收走）就收掉小窗；「連線不穩」（disconnected）可能自己恢復，只顯示文字。
    // 這邊收掉也通知 Rust 結束這次取景，手機那邊如果還活著就會跟著收掉相機
    pc.addEventListener('connectionstatechange', () => {
      if (live.pc !== pc) return;
      if (pc.connectionState === 'failed' || pc.connectionState === 'closed') return void stop();
      setStatus(STATE_TEXT[pc.connectionState] ?? '連線中…');
    });
    await pc.setRemoteDescription({ type: 'offer', sdp });
    await pc.setLocalDescription(await pc.createAnswer());
    await waitIceComplete(pc);
    if (live.pc !== pc) return;
    await invoke('phone_camera_answer', { session, sdp: pc.localDescription.sdp });
  };

  // Rust 轉來的：手機開了取景。已經有舊的就先收掉（手機重開）；立刻回 true，連線在背景建立
  const offer = ({ session, sdp }) => {
    teardown();
    receive({ session, sdp }).catch((error) => setStatus(`接不上手機：${errorText(error)}`));
    return true;
  };

  // 沒有取景就丟出說明，Claude 會轉告使用者
  const requireLive = () => {
    const { pc, video } = live;
    if (!pc || pc.connectionState !== 'connected' || !video?.videoWidth) {
      throw new Error('目前沒有手機即時取景（手機沒開「取景中」、使用者在小窗按了停止，或電腦還沒收到畫面）。請使用者在手機連線頁按「開啟取景」，並讓手機畫面亮著');
    }
    return live;
  };

  // Claude 要畫面：從正在播的影片擷取一張完整解析度的 JPEG（回 base64，Rust 存成檔案）
  const snapshot = async () => {
    const { video } = requireLive();
    const canvas = make('canvas', { width: video.videoWidth, height: video.videoHeight });
    canvas.getContext('2d').drawImage(video, 0, 0, canvas.width, canvas.height);
    setNote(`Claude 剛剛看了一張（${new Date().toLocaleTimeString('zh-TW', { hour12: false })}）`);
    return canvas.toDataURL('image/jpeg', SNAPSHOT_JPEG_QUALITY).split(',')[1];
  };

  const base64Of = (blob) =>
    new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.addEventListener('load', () => resolve(reader.result.split(',')[1]));
      reader.addEventListener('error', () => reject(reader.error));
      reader.readAsDataURL(blob);
    });

  // 等 ms 毫秒；取景中途停止就不等了
  const waitWhileLive = ({ ms, signal }) =>
    new Promise((resolve) => {
      const timer = setTimeout(resolve, ms);
      signal.addEventListener('abort', () => {
        clearTimeout(timer);
        resolve();
      });
    });

  const requireNotStopped = (signal) => {
    if (signal.aborted) throw new Error('使用者中途停止了取景，留著的畫面已經丟掉，沒有拿到');
  };

  const startOf = ({ startAt, now, durationMs }) => {
    if (startAt == null) return now - durationMs;
    const from = parseClock({ clock: startAt, now });
    if (from == null) throw new Error('start_at 看不懂：要填拼圖上某一格右上角的時刻，例如 14:03:22.4');
    return from;
  };

  // Claude 要一段：剛剛過去的（when: 'past'）、從現在起的（'next'），或上一張拼圖裡某個時刻開始的一小段（startAt）。
  // 回 { png: base64, summary }，Rust 存成檔案
  const clip = async ({ when = 'past', seconds, frames: count = DEFAULT_CELLS, startAt = null }) => {
    const { tape } = requireLive();
    const { signal } = tape.stopper;
    const durationMs = seconds * 1000;
    if (when === 'next') {
      setNote(`🔴 Claude 正在看接下來的 ${seconds} 秒…`);
      await waitWhileLive({ ms: durationMs, signal });
      requireNotStopped(signal);
    }
    const from = startOf({ startAt, now: Date.now(), durationMs });
    const oldest = tape.frames[0]?.at ?? Infinity;
    const pool = [...tape.held.filter(({ at }) => at < oldest), ...tape.frames];
    const available = framesBetween({ frames: pool, from, to: from + durationMs });
    if (!available.length) {
      setNote('');
      throw new Error(startAt == null ? '這段時間沒有收到手機的畫面（剛開始取景，或連線不穩）' : `${startAt} 起的這段已經沒有留著了（只留最近 ${KEEP_SECONDS} 秒，和上一張拼圖的那一段）`);
    }
    // 細看不換掉原本那一段，才能再細看別的地方
    if (startAt == null) Object.assign(tape, { held: available, heldUntil: Date.now() + HELD_MS });
    const picked = pickFrames({ frames: available, count: Math.min(count, MAX_CELLS) });
    const { blob, layout } = await composeSheet(picked);
    const png = await base64Of(blob);
    requireNotStopped(signal);
    setNote(`Claude 剛剛拿走了 ${clockLabel(picked[0].at)}～${clockLabel(picked.at(-1).at)} 這段（${picked.length} 格）`);
    return { png, summary: describeClip({ picked, available: available.length, layout }) };
  };

  window.__paPhoneCam = { offer, stop, snapshot, clip };

  // 主視窗剛載入（或重新整理）時，手機可能已經送來 offer 卻錯過通知：補問一次
  invoke('phone_camera_pending')
    .then((pending) => pending && offer(pending))
    .catch((error) => console.warn('查詢手機取景失敗：', error));
})();
