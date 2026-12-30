// 頭像卡片旁的 RPG 對話框：agent 做完了、或在等你回應時，提示你點進去看。點對話框就切到那個 agent。
// - 做完了（server 的 agentStatus 變成 waiting）：點進那個 agent 的終端機看過就消失；它又開始跑也消失
// - 問問題（AskUserQuestion、等核准計畫）／等權限：狀態解除（回答完、或關掉問題）就消失；資料來自 agent-status.js 的 waitingAgents
// - 有人留言（訪客在分享出去的頁面上留言，share-panel.js 呼叫 app().notifyFeedback）：跳在做那一頁的 session 旁邊，
//   點了切過去並打開工作區的「🔌 公開網址」分頁；看到那個分頁就消失
// 正在看的那個 agent 不顯示（留言例外：正在看但沒開公開網址分頁也顯示）。啟動時已經停著的 agent 不算「做完」（這次開程式後有看到它跑過才算），避免重開就整排冒出來
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const LAYER_ID = 'pa-card-callouts';
  const REFRESH_MS = 300;
  const GAP_PX = 10;
  const MESSAGES = {
    question: '❓ 我有問題想問你！',
    permission: '❗ 需要你核准一下！',
    done: '✅ 我做完了！點我看看',
    feedback: '💬 有人留言給你！點我看',
  };

  const app = () => window.__pixelAgentsApp;
  // 這次開程式後跑過的 agent，與跑完還沒被看過的 agent
  const hasRun = new Set();
  const unseenDone = new Set();
  // 有新留言還沒看的 session
  const unseenFeedback = new Set();
  // 出現一陣子沒理會就自動收起來的對話框（agentId:kind），免得一直擋著畫面。只藏對話框：卡片角落的小圓點、工作列徽章、收件匣照舊提醒；
  // 那個提示消失（回答了、看過了）後再出現就會重新顯示
  const dismissed = new Set();
  const AUTO_DISMISS_MS = 5000;
  // 滑鼠停在卡片（或對話框本身）上時，被收起來的對話框暫時浮出來，看它要你做什麼；離開一下子才收回去，這樣滑鼠才來得及從卡片移到對話框上
  const HOVER_LEAVE_MS = 400;
  const hover = { agentId: null, leaveAt: 0 };
  // 對話框「真的顯示在畫面上」累積了幾毫秒。視窗看不到時計時器不跑（ticker.js），所以每次只加一個 tick 的長度，離開很久再回來不會一回來就被收掉
  const shownMs = new Map();
  const tickClock = { last: 0 };

  const shownAgentId = () => app().terminalState().shownAgentId;

  // 使用者是不是正在看工坊：開著子母畫面、人在別的程式時，「正在看的那個 agent」做完也要記下來
  const isLooking = () => !window.__paOfficePopup || (!document.hidden && document.hasFocus());

  const onServerMessage = (message) => {
    if (message.type !== 'agentStatus') return;
    const agentId = Number(message.id);
    if (message.status === 'active') {
      hasRun.add(agentId);
      unseenDone.delete(agentId);
      return;
    }
    if (message.status === 'waiting' && hasRun.has(agentId) && (agentId !== shownAgentId() || !isLooking())) unseenDone.add(agentId);
  };

  // 每個 agent 要顯示哪一種提示（純計算）：等你回應 > 有人留言 > 做完了；留言連正在看的 agent 也顯示
  const calloutsOf = ({ waiting, feedback, done, shownId }) => {
    const waitingIds = new Set(waiting.map(({ agentId }) => agentId));
    const feedbackIds = [...feedback].filter((id) => !waitingIds.has(id));
    const taken = new Set([...waitingIds, ...feedbackIds]);
    return [
      ...waiting.filter(({ agentId }) => agentId !== shownId).map(({ agentId, kind }) => ({ agentId, kind })),
      ...feedbackIds.map((agentId) => ({ agentId, kind: 'feedback' })),
      ...[...done].filter((id) => !taken.has(id) && id !== shownId).map((agentId) => ({ agentId, kind: 'done' })),
    ];
  };
  // 正在看這個 agent、公開網址視窗也開著，就算看過留言
  const isFeedbackSeen = (agentId) => agentId === shownAgentId() && Boolean(window.__paShare?.isFloatingOpen());

  // 頭像卡片：辦公室畫面在右上角、有終端機時在左邊那一欄（用「裡面有頭像畫布」認卡片，同 card-badges.js）
  const cardElementOf = (agentId) =>
    [...document.querySelectorAll(`[data-pa-agent-id="${agentId}"]`)].find((el) => el.querySelector('canvas') && el.getBoundingClientRect().width > 0) ?? null;

  // 卡片在畫面右半邊就把對話框放左邊（尾巴朝右），反之放右邊
  const placeBeside = ({ bubble, card }) => {
    const rect = card.getBoundingClientRect();
    const isCardOnRight = rect.left + rect.width / 2 > window.innerWidth / 2;
    bubble.dataset.side = isCardOnRight ? 'left' : 'right';
    const top = Math.max(4, rect.top + rect.height / 2 - bubble.offsetHeight / 2);
    const left = isCardOnRight ? rect.left - bubble.offsetWidth - GAP_PX : rect.right + GAP_PX;
    Object.assign(bubble.style, { top: `${top}px`, left: `${Math.max(4, left)}px` });
  };

  const layerOf = () =>
    document.getElementById(LAYER_ID) ?? document.body.appendChild(Object.assign(document.createElement('div'), { id: LAYER_ID }));

  // ---- 工作列（attention.rs）：對話框出現時一起提醒 ----
  // 徽章：有對話框就在工作列圖示掛最要緊的那一種（等核准 > 問問題 > 做完了），都沒有就拿掉。
  // 泡泡：新出現的對話框、而且視窗不在前景時，在螢幕右下角跳一下（popBubble）；「做完了」另外發系統通知、閃工作列
  // （問問題、等核准的系統通知由 notify.js 發）。啟動時已經在的不跳，避免重開程式就一直跳
  const keyOf = ({ agentId, kind }) => `${agentId}:${kind}`;
  const BADGE_ORDER = ['permission', 'question', 'done'];
  const BUBBLE_KINDS = new Set(['question', 'permission', 'done']);
  const BUBBLE_TEXT = { question: '❓ 我有問題想問你！', permission: '❗ 需要你核准一下！', done: '✅ 我做完了！點我看看' };
  const attention = { badge: undefined, tip: undefined, seen: new Set(), isFirst: true };
  // 工作列圖示的提示（接在視窗標題後面，滑過去會看到）：最要緊的那一個＋共幾個
  const TIP_TEXT = { permission: '❗ {name} 在等你核准', question: '❓ {name} 在問你', done: '✅ {name} 做完了' };
  const TIP_DETAIL_MAX = 30;
  // 細節（做完了：回覆開頭；問問題、等核准：問題文字或要執行的工具）：從對話紀錄讀，每個提示只讀到一次就記下來；
  // 提示剛出現時紀錄可能還沒寫進去，所以讀不到的隔一陣子再試，試幾次就放棄，不一直讀檔
  const DETAIL_KINDS = new Set(['done', 'question', 'permission']);
  const DETAIL_RETRY_MS = 2000;
  const DETAIL_MAX_TRIES = 5;
  const details = new Map();
  const detailOf = (callout) => {
    const key = keyOf(callout);
    const entry = details.get(key) ?? { text: '', at: 0, tries: 0, isLoading: false };
    details.set(key, entry);
    const sessionId = app().sessionOf?.(callout.agentId) ?? null;
    const folder = app().directoryNameOf?.(callout.agentId) ?? null;
    const isWaiting = entry.isLoading || Date.now() - entry.at < DETAIL_RETRY_MS;
    if (entry.text || isWaiting || entry.tries >= DETAIL_MAX_TRIES || !(sessionId || folder) || !DETAIL_KINDS.has(callout.kind)) return entry.text;
    Object.assign(entry, { isLoading: true, at: Date.now(), tries: entry.tries + 1 });
    callInvoke('agent_detail', { sessionId, folder, kind: callout.kind })
      .then((text) => { entry.text = text ?? ''; }, () => {})
      .finally(() => { entry.isLoading = false; });
    return entry.text;
  };
  // 設定面板的兩個勾選（settings-integration.js）：工作列徽章、右下角泡泡，預設都開；記在 localStorage
  const ATTENTION_KEYS = { badge: 'pixel-agents-app:attention-badge', bubble: 'pixel-agents-app:attention-bubble' };
  const readSetting = (key) => {
    try {
      return localStorage.getItem(key) !== '0';
    } catch {
      return true;
    }
  };
  const settings = { badge: readSetting(ATTENTION_KEYS.badge), bubble: readSetting(ATTENTION_KEYS.bubble) };
  const saveSetting = ({ name, isOn }) => {
    settings[name] = isOn;
    try {
      localStorage.setItem(ATTENTION_KEYS[name], isOn ? '1' : '0');
    } catch {
      // 存不進去就只在這次開著的時候有效
    }
    // 徽章關掉要馬上拿掉；打開時讓下一次同步重新掛上
    if (name === 'badge') attention.badge = undefined;
  };
  window.__paAttention = {
    isBadgeOn: () => settings.badge,
    setBadge: (isOn) => saveSetting({ name: 'badge', isOn }),
    isBubbleOn: () => settings.bubble,
    setBubble: (isOn) => saveSetting({ name: 'bubble', isOn }),
  };
  const callInvoke = (command, args) => window.__TAURI_INTERNALS__?.invoke(command, args) ?? Promise.reject(new Error('沒有 Tauri'));
  // 提醒氣泡：Windows 跳在螢幕右下角的獨立小視窗（attention.rs；工坊被別的視窗蓋住時也看得到），
  // Mac 或小視窗開不起來時畫在這個視窗的右下角。已經有就換成新的內容；幾秒後自己收起來
  const BUBBLE_STYLE_ID = 'pa-attention-bubble-style';
  const BUBBLE_ID = 'pa-attention-bubble';
  const BUBBLE_SHOW_MS = 8000;
  // 比跳出視窗的遮罩（2000，ui-kit.js）低：有對話框時不蓋在上面
  const BUBBLE_Z_INDEX = 1500;
  const bubbleTimer = { id: null };
  const closeBubble = () => {
    clearTimeout(bubbleTimer.id);
    document.getElementById(BUBBLE_ID)?.remove();
  };
  const installBubbleStyle = () => {
    if (document.getElementById(BUBBLE_STYLE_ID)) return;
    const style = Object.assign(document.createElement('style'), { id: BUBBLE_STYLE_ID });
    style.textContent = `
      #${BUBBLE_ID} {
        position: fixed; right: 16px; bottom: 16px; z-index: ${BUBBLE_Z_INDEX}; box-sizing: border-box; display: flex; align-items: center; gap: 10px;
        width: 340px; max-width: calc(100vw - 32px); padding: 8px 10px 8px 14px; cursor: pointer; user-select: none; color: #fff; background: #1a1a3a;
        border: 3px double #e8c04a; font: 15px "Segoe UI Variable Text", "Segoe UI", "Microsoft JhengHei UI", sans-serif;
      }
      #${BUBBLE_ID}:hover { background: #24244a; }
      /* 頁面的像素字型規則會直接套到每個元素上，連子元素一起指定，英文與數字才跟中文一樣好讀 */
      #${BUBBLE_ID}, #${BUBBLE_ID} * { font-family: var(--pa-font, "Segoe UI", "Microsoft JhengHei UI", sans-serif); }
      #${BUBBLE_ID} .pa-bubble-text { flex: 1; min-width: 0; }
      #${BUBBLE_ID} .pa-bubble-name { font-size: 12px; color: #e8c04a; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
      #${BUBBLE_ID} .pa-bubble-message { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
      #${BUBBLE_ID} .pa-bubble-detail { margin-top: 2px; font-size: 13px; color: #ffffffd0; overflow: hidden; display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow-wrap: anywhere; }
      #${BUBBLE_ID} .pa-bubble-detail:empty { display: none; }
      #${BUBBLE_ID} .pa-bubble-close { flex: none; width: 26px; height: 26px; padding: 0; cursor: pointer; color: #ffffffb0; background: transparent; border: 0; font: inherit; }
      #${BUBBLE_ID} .pa-bubble-close:hover { color: #fff; }
    `;
    document.head.append(style);
  };
  const showBubble = ({ agentId, kind, name, message, detail }) => {
    installBubbleStyle();
    closeBubble();
    const make = (className, text) => Object.assign(document.createElement('div'), { className, textContent: text });
    const text = Object.assign(document.createElement('div'), { className: 'pa-bubble-text' });
    // 名字、內容一律當文字放進去，不經過 HTML
    text.append(make('pa-bubble-name', String(name ?? '')), make('pa-bubble-message', String(message ?? '')), make('pa-bubble-detail', String(detail ?? '')));
    const close = Object.assign(document.createElement('button'), { type: 'button', className: 'pa-bubble-close', textContent: '✕', title: '關掉' });
    close.addEventListener('click', (event) => {
      event.stopPropagation();
      closeBubble();
    });
    const bubble = Object.assign(document.createElement('div'), { id: BUBBLE_ID, title: '點一下切過去' });
    bubble.dataset.key = keyOf({ agentId, kind });
    bubble.addEventListener('click', () => {
      closeBubble();
      window.__paAttentionOpen?.(agentId);
    });
    bubble.append(text, close);
    document.body.append(bubble);
    bubbleTimer.id = setTimeout(closeBubble, BUBBLE_SHOW_MS);
  };
  // 沒取名的 agent 名字是空字串，所以用 || 不用 ??
  const nameOf = (agentId) => app().agentNameOf?.(agentId) || `Agent ${agentId}`;
  // 工作列圖示的提示文字（純計算）：最要緊的那一個，多於一個時加「（共 N 個）」，有細節就接在後面
  const tipOf = ({ callouts, detailFor }) => {
    const pending = BADGE_ORDER.flatMap((kind) => callouts.filter((callout) => callout.kind === kind));
    const top = pending[0];
    if (!top) return null;
    const detail = detailFor(top);
    const count = pending.length > 1 ? `（共 ${pending.length} 個）` : '';
    const clipped = detail.length > TIP_DETAIL_MAX ? `${detail.slice(0, TIP_DETAIL_MAX)}…` : detail;
    return `${TIP_TEXT[top.kind].replace('{name}', nameOf(top.agentId))}${count}${clipped ? `：${clipped}` : ''}`;
  };
  const IS_WINDOWS = /Win/.test(navigator.platform);
  // 螢幕角落那個小視窗目前顯示的提示與已經送過去的細節
  const screenBubble = { key: null, detail: '' };
  const popBubble = async ({ agentId, kind, name, message, detail }) => {
    if (!IS_WINDOWS) return showBubble({ agentId, kind, name, message, detail });
    try {
      // 回 false＝主視窗其實在前景（卡片旁就有對話框），不必再跳
      const isShown = await callInvoke('attention_bubble', { agentId, name, message, detail });
      if (isShown) Object.assign(screenBubble, { key: keyOf({ agentId, kind }), detail });
    } catch (error) {
      console.warn('螢幕角落的提醒泡泡開不起來，改畫在視窗裡', error);
      showBubble({ agentId, kind, name, message, detail });
    }
  };
  const fillScreenBubbleDetail = () => {
    const detail = details.get(screenBubble.key)?.text ?? '';
    if (!screenBubble.key || !detail || detail === screenBubble.detail) return;
    screenBubble.detail = detail;
    callInvoke('attention_bubble_detail', { agentId: Number(screenBubble.key.split(':')[0]), detail }).catch(() => {});
  };
  // 右下角氣泡還開著時，細節讀到了就補上去（氣泡出現時通常還沒讀到）
  const fillBubbleDetail = () => {
    fillScreenBubbleDetail();
    const bubble = document.getElementById(BUBBLE_ID);
    const detail = details.get(bubble?.dataset.key)?.text ?? '';
    const element = bubble?.querySelector('.pa-bubble-detail');
    if (element && element.textContent !== detail) element.textContent = detail;
  };
  const syncAttention = (callouts) => {
    const kinds = new Set(callouts.map(({ kind }) => kind));
    const badge = settings.badge ? BADGE_ORDER.find((kind) => kinds.has(kind)) ?? null : null;
    const tip = settings.badge ? tipOf({ callouts, detailFor: detailOf }) : null;
    if (badge !== attention.badge || tip !== attention.tip) {
      Object.assign(attention, { badge, tip });
      window.__paAttentionTip = tip;
      window.__paWindowTitleSync?.();
      callInvoke('attention_badge', { kind: badge, tip }).catch((error) => console.warn('工作列徽章失敗', error));
    }
    callouts.forEach(detailOf);
    fillBubbleDetail();
    const alerting = callouts.filter(({ kind }) => BUBBLE_KINDS.has(kind));
    const fresh = attention.isFirst ? [] : alerting.filter((callout) => !attention.seen.has(keyOf(callout)));
    attention.isFirst = false;
    attention.seen = new Set(alerting.map(keyOf));
    if (document.hasFocus()) return;
    fresh.forEach(({ agentId, kind }) => {
      const name = nameOf(agentId);
      if (settings.bubble) popBubble({ agentId, kind, name, message: BUBBLE_TEXT[kind], detail: detailOf({ agentId, kind }) });
      if (kind === 'done') callInvoke('notify_agent', { agentId, title: `${name}做完了`, body: '回到工坊看看' }).catch((error) => console.warn('系統通知失敗', error));
    });
  };

  const ENDED_HINT = '這個 Claude 已經結束了，卡片等一下會自己消失';
  // 正在處理（含對話框還開著）的外部 agent。叫不出視窗時下面會切到它的卡片，切卡片是送一個點擊（notify.js 的 activate），
  // 而卡片被點又會回到這裡（agent-status.js）：不擋的話會一直繞，對話框不停被新的換掉、按鈕永遠按不到
  const focusing = new Set();
  const focusExternal = async (agentId) => {
    if (focusing.has(agentId)) return;
    focusing.add(agentId);
    try {
      await focusExternalOnce(agentId);
    } finally {
      focusing.delete(agentId);
    }
  };
  const focusExternalOnce = async (agentId) => {
    const invoke = window.__TAURI_INTERNALS__?.invoke;
    try {
      if (!invoke) throw new Error('沒有 Tauri');
      const isFocused = await invoke('external_focus', { session: app().sessionOf?.(agentId) ?? null, folder: app().directoryNameOf?.(agentId) ?? null });
      // 那個 Claude 已經結束：pixel-agents 幾秒內會自己把卡片拿掉，只給一行提示。
      // 不跳對話框：它會蓋住整個畫面、讓內建瀏覽器先藏起來，而且卡片消失後還留著問要不要拿掉
      if (isFocused === false) app().showOfficeHint?.(ENDED_HINT);
    } catch (error) {
      // 還在跑、只是找不到視窗的：帶出主視窗（可能是從工作列的泡泡點進來的，主視窗不在前面）切到它的卡片，並問要不要拿掉
      await callInvoke('attention_show_main', { agentId }).catch(() => app().activateAgent?.(agentId));
      const isRemoving = await window.__paUi?.confirm({ title: '叫不出它所在的視窗', lines: [String(error?.message ?? error)], okText: '從辦公室拿掉', cancelText: '知道了' });
      if (isRemoving) window.__paExternalAgents?.remove(agentId);
    }
  };
  // 卡片、小人被點到的外部 agent 也一樣叫出它所在的視窗（agent-status.js、agent-control.js 用）
  app().openExternalAgent = focusExternal;
  // 提醒氣泡被點（上面的 showBubble）：跟點卡片旁的對話框一樣，外部 agent 叫出它所在的視窗，其他的帶出主視窗並切過去
  window.__paAttentionOpen = (agentId) => {
    if (app().isExternalAgent?.(agentId)) return void focusExternal(agentId);
    callInvoke('attention_show_main', { agentId }).catch((error) => console.warn('帶出主視窗失敗', error));
  };

  const bubbleFor = ({ layer, agentId }) => {
    const existing = layer.querySelector(`[data-agent-id="${agentId}"]`);
    if (existing) return existing;
    const bubble = Object.assign(document.createElement('button'), { type: 'button', className: 'pa-callout' });
    bubble.dataset.agentId = String(agentId);
    // 「做完了」才有的「交給…」：不切過去，直接選誰接手（交接流程在 agent-handoff.js）
    const handoffButton = Object.assign(document.createElement('span'), { className: 'pa-callout-act', textContent: '🤝 交給…', title: '把它的成果交給另一個 agent 接手' });
    handoffButton.setAttribute('role', 'button');
    handoffButton.hidden = true;
    handoffButton.addEventListener('click', (event) => {
      event.stopPropagation();
      const rect = handoffButton.getBoundingClientRect();
      window.__paHandoffPick?.({ from: agentId, x: rect.left, y: rect.bottom });
    });
    bubble.append(
      Object.assign(document.createElement('span'), { className: 'pa-callout-text' }),
      handoffButton,
      Object.assign(document.createElement('span'), { className: 'pa-callout-next', textContent: '▼' }),
    );
    bubble.addEventListener('click', () => {
      // 「做完了」點了就算看過：立刻拿掉。外部 agent 點了是叫出 VS Code 等視窗，小程式這邊不會切過去，不拿掉的話會一直留著
      if (bubble.dataset.kind === 'done') {
        unseenDone.delete(agentId);
        bubble.remove();
      }
      // 外部 agent（在 VS Code、終端機裡開的 Claude）：小程式裡沒有它的終端機可以回答，改叫出它所在的視窗；叫不出來再切到它的卡片
      if (bubble.dataset.kind !== 'feedback' && app().isExternalAgent?.(agentId)) return void focusExternal(agentId);
      if (bubble.dataset.kind !== 'feedback') return app().activateAgent?.(agentId);
      unseenFeedback.delete(agentId);
      app().activateAgent?.(agentId);
      window.__paShare?.openFloating();
    });
    layer.append(bubble);
    return bubble;
  };

  // 對話框被自動收起來但事情還沒處理：在卡片右下角留一個依類型上色的小圓點（顏色同對話框的邊框）
  const DOT_SIZE_PX = 12;
  const renderDots = ({ layer, hidden }) => {
    const wanted = new Map(hidden.map(({ agentId, kind, card }) => [String(agentId), { kind, rect: card.getBoundingClientRect() }]));
    [...layer.querySelectorAll('.pa-callout-dot')].filter((el) => !wanted.has(el.dataset.dotAgentId)).forEach((el) => el.remove());
    wanted.forEach(({ kind, rect }, agentId) => {
      const dot = layer.querySelector(`.pa-callout-dot[data-dot-agent-id="${agentId}"]`) ?? layer.appendChild(Object.assign(document.createElement('span'), { className: 'pa-callout-dot' }));
      const position = { left: `${rect.right - DOT_SIZE_PX - 2}px`, top: `${rect.bottom - DOT_SIZE_PX - 2}px` };
      if (dot.dataset.dotAgentId !== agentId) dot.dataset.dotAgentId = agentId;
      if (dot.dataset.kind !== kind) dot.dataset.kind = kind;
      Object.entries(position).filter(([key, value]) => dot.style[key] !== value).forEach(([key, value]) => (dot.style[key] = value));
      const title = `${nameOf(agentId)}：${MESSAGES[kind]}`;
      if (dot.title !== title) dot.title = title;
    });
  };

  const syncAttentionOnly = () => {
    if (!app()?.waitingAgents) return;
    syncAttention(calloutsOf({ waiting: app().waitingAgents(), feedback: unseenFeedback, done: unseenDone, shownId: shownAgentId() }));
  };

  const render = () => {
    if (!app()?.waitingAgents) return;
    const shownId = shownAgentId();
    // 點進去看過了：做完的提示消失
    if (shownId != null && isLooking()) unseenDone.delete(shownId);
    [...unseenFeedback].filter(isFeedbackSeen).forEach((id) => unseenFeedback.delete(id));
    const layer = layerOf();
    const callouts = calloutsOf({ waiting: app().waitingAgents(), feedback: unseenFeedback, done: unseenDone, shownId });
    syncAttention(callouts);
    // 提示已經消失（回答了、看過了）的就忘掉，下次再出現才會重新顯示
    const activeKeys = new Set(callouts.map(keyOf));
    [...details.keys()].filter((key) => !activeKeys.has(key)).forEach((key) => details.delete(key));
    [...dismissed].filter((key) => !activeKeys.has(key)).forEach((key) => dismissed.delete(key));
    const withCards = callouts
      .map((callout) => ({ ...callout, card: cardElementOf(callout.agentId) }))
      .filter(({ card }) => card && card.style.display !== 'none');
    const now = Date.now();
    const elapsed = Math.min(now - (tickClock.last || now), REFRESH_MS * 3);
    tickClock.last = now;
    [...shownMs.keys()].filter((key) => !activeKeys.has(key)).forEach((key) => shownMs.delete(key));
    withCards
      .filter((callout) => !dismissed.has(keyOf(callout)))
      .forEach((callout) => {
        const total = (shownMs.get(keyOf(callout)) ?? 0) + elapsed;
        shownMs.set(keyOf(callout), total);
        if (total >= AUTO_DISMISS_MS) dismissed.add(keyOf(callout));
      });
    if (hover.agentId != null && hover.leaveAt && now >= hover.leaveAt) Object.assign(hover, { agentId: null, leaveAt: 0 });
    const isShownNow = (callout) => !dismissed.has(keyOf(callout)) || String(callout.agentId) === hover.agentId;
    const shown = withCards.filter(isShownNow);
    const hidden = withCards.filter((callout) => !isShownNow(callout));
    const shownIds = new Set(shown.map(({ agentId }) => String(agentId)));
    [...layer.querySelectorAll('.pa-callout')].filter((el) => !shownIds.has(el.dataset.agentId)).forEach((el) => el.remove());
    renderDots({ layer, hidden });
    shown.forEach(({ agentId, kind, card }) => {
      const bubble = bubbleFor({ layer, agentId });
      bubble.dataset.kind = kind;
      const text = bubble.querySelector('.pa-callout-text');
      const detail = detailOf({ agentId, kind });
      const label = `${MESSAGES[kind]}\n${detail}`;
      if (text.dataset.label !== label) {
        text.dataset.label = label;
        const detailLine = Object.assign(document.createElement('span'), { className: 'pa-callout-detail', textContent: detail });
        text.replaceChildren(document.createTextNode(MESSAGES[kind]), ...(detail ? [detailLine] : []));
      }
      // 只有小程式開的（有終端機、讀得到成果）agent 做完才能交接
      const canHandOff = kind === 'done' && app().terminalState().agentIds.includes(agentId);
      const handoffButton = bubble.querySelector('.pa-callout-act');
      if (handoffButton.hidden === canHandOff) handoffButton.hidden = !canHandOff;
      bubble.title = `${nameOf(agentId)}：${kind === 'feedback' ? '點一下看留言' : '點一下切過去'}`;
      placeBeside({ bubble, card });
    });
  };

  const css = `
    #${LAYER_ID} { position: fixed; inset: 0; z-index: 70; pointer-events: none; }
    #${LAYER_ID} .pa-callout {
      position: fixed; pointer-events: auto; cursor: pointer; display: flex; align-items: flex-end; gap: 6px;
      max-width: 240px; padding: 8px 12px 6px; text-align: left; white-space: nowrap;
      font: 14px system-ui, "Microsoft JhengHei", "PingFang TC", sans-serif; color: #fff;
      background: #1b1f4b; border: 3px double #fff; outline: 2px solid #0a0c24; box-shadow: 4px 4px 0 #0008;
      animation: pa-callout-pop .18s steps(3) both;
    }
    #${LAYER_ID} .pa-callout:hover { background: #262b66; }
    #${LAYER_ID} .pa-callout, #${LAYER_ID} .pa-callout * { font-family: var(--pa-font, system-ui, "Microsoft JhengHei", sans-serif); }
    #${LAYER_ID} .pa-callout[data-kind="done"] { border-color: #b6f5c4; }
    #${LAYER_ID} .pa-callout[data-kind="question"] { border-color: #ffe08a; }
    #${LAYER_ID} .pa-callout[data-kind="permission"] { border-color: #ffb3a8; }
    #${LAYER_ID} .pa-callout[data-kind="feedback"] { border-color: #c9b8ff; }
    /* 尾巴：朝卡片那邊的小三角 */
    #${LAYER_ID} .pa-callout::after {
      content: ''; position: absolute; top: 50%; width: 0; height: 0; transform: translateY(-50%);
      border-top: 7px solid transparent; border-bottom: 7px solid transparent;
    }
    #${LAYER_ID} .pa-callout[data-side="left"]::after { right: -12px; border-left: 9px solid #fff; }
    #${LAYER_ID} .pa-callout[data-side="right"]::after { left: -12px; border-right: 9px solid #fff; }
    #${LAYER_ID} .pa-callout-dot { position: fixed; width: 12px; height: 12px; box-sizing: border-box; border-radius: 50%; border: 2px solid #1b1f4b; background: #b6f5c4; pointer-events: none; animation: pa-callout-blink 1.4s steps(2) infinite; }
    #${LAYER_ID} .pa-callout-dot[data-kind="question"] { background: #ffe08a; }
    #${LAYER_ID} .pa-callout-dot[data-kind="permission"] { background: #ffb3a8; }
    #${LAYER_ID} .pa-callout-dot[data-kind="feedback"] { background: #c9b8ff; }
    #${LAYER_ID} .pa-callout-detail { display: block; margin-top: 2px; font-size: 12px; opacity: .85; white-space: normal; overflow-wrap: anywhere; }
    #${LAYER_ID} .pa-callout-act { padding: 0 6px; font-size: 12px; border: 1px solid #fff8; }
    #${LAYER_ID} .pa-callout-act:hover { background: #3a4090; }
    #${LAYER_ID} .pa-callout-next { font-size: 10px; animation: pa-callout-blink 1s steps(2) infinite; }
    @keyframes pa-callout-blink { 50% { opacity: 0; } }
    @keyframes pa-callout-pop { from { transform: scale(.6); opacity: 0; } to { transform: scale(1); opacity: 1; } }
  `;

  // 滑鼠移到哪個 agent 的卡片（或它的對話框）上：回傳 agentId 字串，其他地方回傳 null
  const hoverTargetOf = (target) => {
    const bubble = target.closest?.('.pa-callout');
    if (bubble) return bubble.dataset.agentId;
    const card = target.closest?.('[data-pa-agent-id]');
    return card?.querySelector('canvas') ? card.dataset.paAgentId : null;
  };
  const onHover = (event) => {
    const agentId = hoverTargetOf(event.target);
    if (agentId == null) {
      if (hover.agentId != null && !hover.leaveAt) hover.leaveAt = Date.now() + HOVER_LEAVE_MS;
      return;
    }
    const isChanged = hover.agentId !== agentId;
    Object.assign(hover, { agentId, leaveAt: 0 });
    // 只有這個 agent 的對話框被收起來時才需要立刻重畫，其他情況等下一次同步
    if (isChanged && [...dismissed].some((key) => key.startsWith(`${agentId}:`))) render();
  };

  const start = () => {
    document.addEventListener('mouseover', onHover, true);
    document.head.append(Object.assign(document.createElement('style'), { textContent: css }));
    app().onServerMessage(onServerMessage);
    // 子母畫面的「做完了」標示跟卡片對話框用同一份紀錄
    app().isUnseenDone = (agentId) => unseenDone.has(agentId);
    app().markSeen = (agentId) => unseenDone.delete(agentId);
    app().notifyFeedback = (agentId) => {
      if (agentId != null) unseenFeedback.add(agentId);
    };
    // 視窗最小化、被蓋住時也要發「做完了」的系統通知與工作列徽章（人不在電腦前正是最需要的時候），所以用 setInterval：
    // 看得到時整個重畫；看不到時只做通知那一段，不碰畫面
    setInterval(() => (document.hidden ? syncAttentionOnly() : render()), REFRESH_MS);
    // 點頭像卡片也算看過「做完了」：外部 agent 點卡片不會切過去（shownId 不變），不清的話提示一直留著。
    // capture 階段才收得到（卡片自己的點擊處理可能擋掉冒泡）
    document.addEventListener(
      'click',
      (event) => {
        const card = event.target.closest?.('[data-pa-agent-id]');
        if (!card?.querySelector('canvas')) return;
        const agentId = Number(card.dataset.paAgentId);
        if (!unseenDone.delete(agentId)) return;
        layerOf().querySelector(`[data-agent-id="${agentId}"][data-kind="done"]`)?.remove();
      },
      true,
    );
  };
  if (document.body) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
