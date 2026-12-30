// 辦公室小互動：閒著的角色偶爾講一句固定台詞（碎念）、做個小動作，做完一輪會開心跳一下。
// 台詞都是寫好的（office-fun-calc.js 的預設，或使用者在 office-fun-editor.js 改的），不呼叫模型、不連網。
// - 時機：「閒著」用一個計時器排下一次（隔好幾分鐘才醒一次）；「做完一輪」聽接口的 agentStatus；「開燈／關燈」看 <html data-pa-lights-off>
//   （下班功能設的）。都不輪詢
// - 辦公室看不到、省電模式、關燈中都不講不動；同時只有一個泡泡
// - 小劇場（兩個人湊在一起裝忙、偷看正在忙的人）：這裡只決定什麼時候開演；挑人、走位、被發現就散開在前端的 engine/skits.ts
// - 小動作怎麼畫在前端（frontend/webview-ui/src/office/engine/characterPoses.ts），這裡只決定誰、什麼時候、做哪個
// 入口只在指令面板（commands()），三個開關與台詞都存 localStorage（整份設定匯出會一起帶走）
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const calc = window.__paOfficeFunCalc;
  const SETTINGS_KEY = 'pixel-agents-app:office-lines';
  const SWITCH_KEYS = {
    chatter: 'pixel-agents-app:office-chatter',
    festival: 'pixel-agents-app:office-festival',
    motions: 'pixel-agents-app:office-motions',
    reactions: 'pixel-agents-app:office-reactions',
    pretendBusy: 'pixel-agents-app:office-pretend-busy',
    peeking: 'pixel-agents-app:office-peeking',
    lightSwitch: 'pixel-agents-app:office-light-switch',
    // 這兩個畫在終端機的頭像上（avatar-mood.js）
    dayTally: 'pixel-agents-app:office-day-tally',
    guide: 'pixel-agents-app:office-guide',
    paperPlane: 'pixel-agents-app:office-paper-plane',
    catVisitor: 'pixel-agents-app:office-cat',
    lift: 'pixel-agents-app:office-lift',
    snack: 'pixel-agents-app:office-snack',
    avatarMood: 'pixel-agents-app:avatar-mood',
    petting: 'pixel-agents-app:avatar-petting',
    actionPanel: 'pixel-agents-app:office-action-panel',
    // 看終端機／檔案時用的兩個，畫在前端（components/officeExtras.ts 讀同樣的鍵）
    cardAlive: 'pixel-agents-app:card-alive',
    officeWindow: 'pixel-agents-app:office-window',
    // 這兩個畫在前端（typing/typingEffects.ts 讀同樣的鍵，改名要兩邊一起改）
    hands: 'pixel-agents-app:typing-hands',
    flames: 'pixel-agents-app:typing-flames',
  };
  const BUBBLE_CLASS = 'pa-chatter';
  // 打字特效的種類，畫在前端（components/TypingFlames.tsx 讀同一個鍵）
  const EFFECT_KEY = 'pixel-agents-app:typing-effect';
  const EFFECT_KINDS = Object.freeze([
    { id: 'flames', title: '🔥 火焰' },
    { id: 'flowers', title: '🌸 小花冒出來' },
    { id: 'hearts', title: '💗 愛心泡泡' },
    { id: 'paws', title: '🐾 貓掌印' },
    { id: 'stars', title: '⭐ 星星' },
    { id: 'snow', title: '❄️ 下雪' },
  ]);
  const BUBBLE_SEC = 5;
  const TIP_SEC = 9;
  // 開著多久看一次要不要給提示（今天給過了就什麼都不做）
  const TIP_MINUTES = { from: 2, to: 6 };
  const TALLY_KEY = 'pixel-agents-app:day-tally';
  const GUIDE_KEY = 'pixel-agents-app:guide-seen';
  // 事件（做完一輪、開關燈）的台詞：上一句之後至少隔這麼久，好幾個 agent 接連做完也只講一句
  const EVENT_COOLDOWN_MS = 120_000;
  // 剛做完時頭上有「✓」泡泡（前端顯示 2 秒）：等它收掉再講
  const TURN_DONE_DELAY_MS = 2600;
  // 「最後的指令失敗」緊接在做完的訊息後面送來：晚一點點再跳，才不會一邊抱頭一邊慶祝
  const CHEER_DELAY_MS = 300;
  // 剛載入時 server 會補送每個 agent 的狀態、燈的標記也可能才設上去：都不是現在發生的事
  const STARTUP_QUIET_MS = 8000;
  // 關燈時「下班清單」視窗可能還蓋著辦公室：等它收起來再道別
  const LIGHTS_SETTLE_MS = 400;
  // 泡泡尾巴離角色中心多高（世界像素），坐著的角色圖往下移
  const BUBBLE_LIFT = 26;
  const SITTING_OFFSET = 6;
  const EDGE_GAP_PX = 4;
  // 小劇場隔多久演一場：要偶爾才好笑
  const SKIT_MINUTES = { from: 8, to: 20 };
  // 開關的名字 → 前端 officeState.startSkit 的種類
  const SKIT_KINDS = { pretendBusy: 'busy', peeking: 'peek' };
  // 貓隔多久來一次
  const CAT_MINUTES = { from: 20, to: 45 };
  // 三點那時辦公室看不到、沒人閒著：過一會再試
  const SNACK_RETRY_MS = 5 * 60_000;
  const SNACK_KEY = 'pixel-agents-app:office-snack-day';
  // 這些要自己打開，其他預設開
  const DEFAULT_OFF = ['officeWindow'];
  const IDLE_MOTIONS = ['stretch', 'yawn', 'coffee', 'lookAround', 'hop', 'heart', 'note'];

  const app = () => window.__pixelAgentsApp;
  const startedAt = Date.now();
  const areLightsOff = () => document.documentElement.dataset.paLightsOff === 'true';

  // ---- 設定 ----
  const readItem = (key) => {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  };
  const readAll = () => ({
    settings: calc.parseSettings(readItem(SETTINGS_KEY)),
    switches: Object.fromEntries(Object.entries(SWITCH_KEYS).map(([name, key]) => [name, DEFAULT_OFF.includes(name) ? readItem(key) === '1' : readItem(key) !== '0'])),
  });
  // 讀一次放著，存檔時換新（別的視窗存的由 storage 事件通知）
  const state = { ...readAll(), lastLine: null, lastSpokeAt: -Infinity, bubble: null, timers: {} };
  const listeners = [];
  // 舉手抱頭由前端畫、燈的按鈕由樣式藏：都靠 <html> 上的標記
  const markRoot = () => {
    const { dataset } = document.documentElement;
    dataset.paReactions = state.switches.reactions ? 'on' : 'off';
    dataset.paLightButton = state.switches.lightSwitch ? 'on' : 'off';
    dataset.paLift = state.switches.lift ? 'on' : 'off';
  };
  const refresh = () => {
    Object.assign(state, readAll());
    markRoot();
    if (!state.switches.chatter) dropBubble();
    stopSkitTurnedOff();
    scheduleAll();
    listeners.forEach((listener) => listener());
    window.dispatchEvent(new Event('pa-office-fun-changed'));
  };
  // 存不進去（空間滿了）就丟出去讓呼叫端告訴使用者
  const saveSettings = (settings) => {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(calc.settingsOf(settings)));
    refresh();
  };
  const setSwitch = ({ name, isOn }) => {
    localStorage.setItem(SWITCH_KEYS[name], isOn ? '1' : '0');
    refresh();
  };
  // 今天要佈置哪個節日；關掉節慶就沒有
  const festivalNow = () =>
    state.switches.festival ? calc.festivalOn({ date: new Date(), leadDays: state.settings.festivalDays.lead, trailDays: state.settings.festivalDays.trail }) : null;

  // ---- 碎念泡泡 ----
  // 跟「等你回答」的跳動白泡泡分開：半透明、虛線框、小字、不會動，也不吃滑鼠
  const STYLE = `
    html[data-pa-light-button="off"] #pa-light-switch { display: none; }
    .${BUBBLE_CLASS} {
      position: absolute; left: 0; top: 0; z-index: 2; pointer-events: none; max-width: 220px; padding: 3px 8px; box-sizing: border-box;
      font-family: var(--pa-font) !important; font-size: 12px; line-height: 1.4; text-align: center; overflow-wrap: anywhere;
      color: var(--color-text-muted, #ffffffb0); background: color-mix(in srgb, var(--color-bg, #1e1e2e) 78%, transparent);
      border: 1px dashed color-mix(in srgb, var(--color-text, #ffffff) 35%, transparent); border-radius: 10px;
    }
  `;
  const dropBubble = () => {
    state.bubble?.stopDrawing();
    state.bubble?.node.remove();
    state.bubble = null;
  };
  // 跟著角色走；角色開始忙或時間到就收掉
  const followSpeaker = ({ map, dt, container, characters }) => {
    const { bubble } = state;
    if (!bubble) return;
    bubble.leftSec -= dt;
    const speaker = characters.find(({ id }) => id === bubble.agentId);
    if (!speaker || bubble.leftSec <= 0 || !canChat(speaker)) return dropBubble();
    if (bubble.node.parentElement !== container) container.append(bubble.node);
    const { offsetWidth: width, offsetHeight: height } = bubble.node;
    const lift = speaker.state === 'type' ? SITTING_OFFSET : 0;
    const left = Math.max(EDGE_GAP_PX, Math.min(container.clientWidth - width - EDGE_GAP_PX, map.x(speaker.x) - width / 2));
    const top = Math.max(EDGE_GAP_PX, map.y(speaker.y + lift - BUBBLE_LIFT) - height);
    const transform = `translate(${Math.round(left)}px, ${Math.round(top)}px)`;
    if (bubble.node.style.transform !== transform) bubble.node.style.transform = transform;
  };
  const showBubble = ({ agentId, line, seconds = BUBBLE_SEC }) => {
    dropBubble();
    // 台詞是使用者打的字：只當純文字
    const node = Object.assign(document.createElement('div'), { className: BUBBLE_CLASS, textContent: line });
    state.bubble = { agentId, node, leftSec: seconds, stopDrawing: window.__paOfficeFrame.add(followSpeaker) };
  };

  // ---- 誰可以 ----
  const waitingKindOf = (character) => app().waitingKindOf?.({ character, tools: window.__pixelAgents?.getState()?.agentTools?.[character.id] ?? [] }) ?? null;
  const canChat = (character) => calc.canChat({ character, waitingKind: waitingKindOf(character) });
  // 看得到的辦公室；省電、看不到就是 null
  const visibleOffice = () => {
    if (window.__paPowerSave?.isOn()) return null;
    return app()?.officeStage?.()?.props.officeState ?? null;
  };
  const idleCharacters = (office) => [...office.characters.values()].filter(canChat);

  // 講一句。agentId 有給就只能是它講（它正在忙就算了）；回傳有沒有講
  const speak = ({ lines, agentId = null }) => {
    const office = visibleOffice();
    if (!state.switches.chatter || !office || !lines.length) return false;
    const speakers = idleCharacters(office).filter(({ id }) => agentId === null || id === agentId);
    const speaker = calc.pickOne({ items: speakers, roll: Math.random() });
    if (!speaker) return false;
    const line = calc.pickLine({ lines, last: state.lastLine, roll: Math.random() });
    Object.assign(state, { lastLine: line, lastSpokeAt: Date.now() });
    showBubble({ agentId: speaker.id, line });
    return true;
  };
  const speakForEvent = ({ id, agentId }) => {
    if (Date.now() - state.lastSpokeAt < EVENT_COOLDOWN_MS) return;
    speak({ lines: calc.linesOf({ settings: state.settings, id }), agentId });
  };

  // ---- 閒著的時候 ----
  const chatIdly = () => {
    if (areLightsOff()) return;
    speak({ lines: calc.idleLines({ settings: state.settings, festivalId: festivalNow(), roll: Math.random() }) });
  };
  const moveIdly = () => {
    const office = visibleOffice();
    if (!office || areLightsOff()) return;
    const mover = calc.pickOne({ items: idleCharacters(office).filter(({ state: pose }) => pose !== 'walk'), roll: Math.random() });
    if (mover) office.playMotion?.(mover.id, calc.pickOne({ items: IDLE_MOTIONS, roll: Math.random() }));
  };
  const skitKindsOn = () => Object.keys(SKIT_KINDS).filter((name) => state.switches[name]).map((name) => SKIT_KINDS[name]);
  const readJson = (key) => {
    try {
      return JSON.parse(readItem(key) ?? 'null');
    } catch {
      return null;
    }
  };
  // 小人嚮導：找一個閒著的角色講一句沒講過的提示；沒人有空就等下一次
  const giveTip = () => {
    const office = visibleOffice();
    if (!office || areLightsOff() || state.bubble) return;
    const day = calc.dayKeyOf(new Date());
    const { seen = [], lastDay = null } = readJson(GUIDE_KEY) ?? {};
    const tip = calc.nextTip({ seen, lastDay, day, isOn: (name) => state.switches[name] });
    const speaker = tip && calc.pickOne({ items: idleCharacters(office), roll: Math.random() });
    if (!speaker) return;
    localStorage.setItem(GUIDE_KEY, JSON.stringify({ seen: [...seen, tip.id], lastDay: day }));
    showBubble({ agentId: speaker.id, line: tip.line, seconds: TIP_SEC });
  };
  // 下班小結：照專案資料夾名稱記今天做完幾輪
  const countTurn = (agentId) => {
    const path = app().directoryOf?.(agentId) ?? app().launchedDirectoryOf?.(agentId);
    const folder = path?.split(/[\\/]/).filter(Boolean).pop() ?? '其他';
    localStorage.setItem(TALLY_KEY, JSON.stringify(calc.addTurn({ tally: readJson(TALLY_KEY), day: calc.dayKeyOf(new Date()), folder })));
  };
  const todayTally = () => (state.switches.dayTally ? calc.tallyOf({ tally: readJson(TALLY_KEY), day: calc.dayKeyOf(new Date()) }) : null);

  // 隨機先試一種，湊不成（沒人閒著、沒人在忙）就試另一種；都不行就等下一次
  const playSkit = () => {
    const office = visibleOffice();
    if (!office || areLightsOff()) return;
    const kinds = skitKindsOn();
    const first = calc.pickOne({ items: kinds, roll: Math.random() });
    [first, ...kinds.filter((kind) => kind !== first)].some((kind) => office.startSkit?.(kind));
  };
  // 演到一半把開關關掉：當場收場
  const stopSkitTurnedOff = () => {
    const office = app()?.officeView?.()?.props.officeState;
    const allowed = [...skitKindsOn(), ...(state.switches.snack ? ['snack'] : [])];
    if (office?.playingSkit && !allowed.includes(office.playingSkit)) office.stopSkit();
  };
  // ---- 貓、點心、紙飛機 ----
  const sendCat = () => Boolean(visibleOffice()?.sendCat?.());
  const serveSnack = () => !areLightsOff() && Boolean(visibleOffice()?.startSkit?.('snack'));
  const msUntilSnack = () => calc.msUntilSnack({ now: new Date(), lastDay: readItem(SNACK_KEY) });
  // 一天一次：一個計時器睡到三點。電腦睡著會讓計時器晚到，醒來時過了點心時間就改排明天
  const scheduleSnack = () => {
    clearTimeout(state.timers.snack);
    if (!state.switches.snack) return;
    state.timers.snack = setTimeout(() => {
      if (msUntilSnack() > 0) return scheduleSnack();
      if (!serveSnack()) {
        state.timers.snack = setTimeout(scheduleSnack, SNACK_RETRY_MS);
        return;
      }
      localStorage.setItem(SNACK_KEY, calc.dayKeyOf(new Date()));
      scheduleSnack();
    }, msUntilSnack());
  };
  // 交接時（agent-handoff.js）叫：辦公室看得到才飛
  const throwPlane = ({ from, to }) => state.switches.paperPlane && Boolean(visibleOffice()?.throwPlane?.(from, to));

  // 一次只排一個計時器，到了才亂數排下一次；開關關著就不排
  const schedule = ({ name, isOn, minutes, task }) => {
    clearTimeout(state.timers[name]);
    if (!isOn) return;
    state.timers[name] = setTimeout(() => {
      schedule({ name, isOn, minutes, task });
      task();
    }, calc.waitMsOf({ minutes, roll: Math.random() }));
  };
  const scheduleAll = () => {
    schedule({ name: 'chatter', isOn: state.switches.chatter, minutes: state.settings.chatMinutes, task: chatIdly });
    schedule({ name: 'motions', isOn: state.switches.motions, minutes: state.settings.motionMinutes, task: moveIdly });
    schedule({ name: 'guide', isOn: state.switches.guide, minutes: TIP_MINUTES, task: giveTip });
    schedule({ name: 'skits', isOn: skitKindsOn().length > 0, minutes: SKIT_MINUTES, task: playSkit });
    schedule({ name: 'cat', isOn: state.switches.catVisitor, minutes: CAT_MINUTES, task: sendCat });
    scheduleSnack();
  };

  // ---- 事件 ----
  const isStartingUp = () => Date.now() - startedAt < STARTUP_QUIET_MS;
  // awaitingInput 是 false 才是「剛做完一輪」：重新連線補送的狀態沒帶這個欄位，閒置提醒是 true
  const onMessage = (message) => {
    if (message.type !== 'agentStatus' || message.status !== 'waiting' || message.awaitingInput !== false) return;
    if (isStartingUp()) return;
    if (state.switches.dayTally) countTurn(message.id);
    if (areLightsOff()) return;
    if (state.switches.motions) setTimeout(() => visibleOffice()?.playMotion?.(message.id, 'cheer'), CHEER_DELAY_MS);
    if (state.switches.chatter) setTimeout(() => !areLightsOff() && speakForEvent({ id: 'turnDone', agentId: message.id }), TURN_DONE_DELAY_MS);
  };
  const watchLights = () => {
    const lights = { isOff: areLightsOff() };
    new MutationObserver(() => {
      const isOff = areLightsOff();
      if (isOff === lights.isOff) return;
      lights.isOff = isOff;
      if (isOff) dropBubble();
      if (isStartingUp()) return;
      // 關燈那一刻道別一句，這句收掉之後就安靜到開燈
      setTimeout(() => areLightsOff() === isOff && speakForEvent({ id: isOff ? 'lightsOff' : 'lightsOn' }), LIGHTS_SETTLE_MS);
    }).observe(document.documentElement, { attributes: true, attributeFilter: ['data-pa-lights-off'] });
  };

  // ---- 指令面板 ----
  const switchCommand = ({ name, title, keywords }) => {
    const isOn = state.switches[name];
    return {
      id: `office-${name}`,
      group: '辦公室',
      title: `${isOn ? '關掉' : '打開'}${title}`,
      keywords: `${keywords} 辦公室 開關 打開 關掉`,
      isAvailable: () => true,
      run: () => setSwitch({ name, isOn: !isOn }),
    };
  };
  const commands = () => [
    {
      id: 'office-ball',
      group: '辦公室',
      title: '🎾 丟球給寵物追',
      keywords: 'ball pet 寵物 小怪獸 玩 丟球 辦公室',
      isAvailable: () => Boolean(window.__paOfficeBall?.canThrow()),
      run: () => window.__paOfficeBall.throwBall(),
    },
    {
      id: 'office-cat-now',
      group: '辦公室',
      title: '🐱 叫貓咪來',
      keywords: 'cat 貓 訪客 鍵盤 辦公室',
      isAvailable: () => true,
      run: () => sendCat() || window.__paUi.notice({ title: '貓咪現在不來', lines: ['要有角色正在位子上忙（而且辦公室看得到、燈開著）牠才會進來。'] }),
    },
    {
      id: 'office-snack-now',
      group: '辦公室',
      title: '🍮 現在發點心',
      keywords: 'snack pudding 點心 布丁 下午茶 辦公室',
      isAvailable: () => true,
      run: () => serveSnack() || window.__paUi.notice({ title: '點心發不出去', lines: ['要有閒著的角色（而且辦公室看得到、燈開著、沒在演別的小劇場）。'] }),
    },
    {
      id: 'office-lines',
      group: '辦公室',
      title: '辦公室互動設定（開關、角色台詞、時機、節日）',
      keywords: 'settings lines chatter 設定 開關 碎念 台詞 自訂 時機 頻率 節慶 小動作 辦公室',
      isAvailable: () => true,
      run: () => window.__paOfficeFunEditor.open(),
    },
    switchCommand({ name: 'hands', title: '跟著敲（打字時角色卡上的小手）', keywords: '打字 小手 鍵盤 貓掌 typing hands' }),
    switchCommand({ name: 'flames', title: '打字特效', keywords: '打字 火焰 小花 愛心 貓掌 星星 下雪 typing flame fire 🔥' }),
    switchCommand({ name: 'reactions', title: '舉手／抱頭反應', keywords: 'reaction 舉手 抱頭 失敗 等回答' }),
    switchCommand({ name: 'lightSwitch', title: '辦公室裡燈的開關按鈕', keywords: 'light 燈 下班 按鈕' }),
    switchCommand({ name: 'avatarMood', title: '頭像表情（終端機裡的笑臉、汗、舉手）', keywords: 'avatar mood 頭像 表情 笑臉 汗 舉手 終端機' }),
    switchCommand({ name: 'petting', title: '摸頭（點終端機裡的頭像）', keywords: 'pet avatar 摸頭 頭像 愛心 終端機' }),
    switchCommand({ name: 'guide', title: '小人嚮導（一天一句小提示）', keywords: 'tip guide 提示 教學 嚮導' }),
    switchCommand({ name: 'dayTally', title: '下班清單裡的今日戰績', keywords: 'tally 下班 小結 戰績 統計' }),
    switchCommand({ name: 'chatter', title: '角色碎念', keywords: 'chatter 台詞 泡泡 說話' }),
    switchCommand({ name: 'motions', title: '角色小動作（伸懶腰、喝咖啡…）', keywords: 'motion 動作 動畫 跳' }),
    switchCommand({ name: 'pretendBusy', title: '兩個角色湊在一起裝忙', keywords: 'skit busy 裝忙 小劇場 指指點點 摸魚' }),
    switchCommand({ name: 'peeking', title: '偷看正在忙的角色', keywords: 'skit peek 偷看 小劇場 眼睛 👀' }),
    switchCommand({ name: 'cardAlive', title: '角色卡小人的表情（舉手、抱頭、打瞌睡）', keywords: 'card 角色卡 表情 睡覺' }),
    switchCommand({ name: 'officeWindow', title: '子母畫面（辦公室浮在最上層）', keywords: 'window pip 子母畫面 辦公室 小窗 浮動 監視 看小人' }),
    switchCommand({ name: 'paperPlane', title: '交接時丟紙飛機', keywords: 'paper plane 紙飛機 交接 傳話' }),
    switchCommand({ name: 'catVisitor', title: '貓咪訪客', keywords: 'cat 貓 訪客 鍵盤' }),
    switchCommand({ name: 'lift', title: '拎起小人（按住拖曳）', keywords: 'lift drag 拎 抓 拖 暈' }),
    switchCommand({ name: 'snack', title: '下午三點的點心時間', keywords: 'snack 點心 布丁 下午茶' }),
    switchCommand({ name: 'festival', title: '節慶佈置', keywords: 'festival 節日 過年 端午 中秋 聖誕 元旦 裝飾' }),
  ];

  // 右上角那排（ui-kit.js 的 __paTopbar）放一顆開關辦公室視窗的按鈕；樣式跟手機、收件匣那幾顆一樣
  const WINDOW_BUTTON_ID = 'pa-office-window-button';
  const WINDOW_BUTTON_STYLE = `
    #${WINDOW_BUTTON_ID} { display: flex; align-items: center; gap: 4px; height: 28px; min-width: 28px; padding: 0 6px; box-sizing: border-box; cursor: pointer;
      font-size: var(--pa-font-size-small); color: var(--color-text, #ffffffe6); background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a); }
    #${WINDOW_BUTTON_ID}:hover { background: var(--color-panel-hover, #3a3a52); }
    #${WINDOW_BUTTON_ID}:focus-visible { outline: 2px solid var(--color-accent-bright, #8b7bff); outline-offset: 1px; }
    #${WINDOW_BUTTON_ID}[aria-pressed="true"] { border-color: var(--color-accent-bright, #8b7bff); }
  `;
  const addWindowButton = () => {
    const button = Object.assign(document.createElement('button'), { id: WINDOW_BUTTON_ID, type: 'button', textContent: '⧉' });
    const show = () => {
      const isOn = state.switches.officeWindow;
      button.setAttribute('aria-pressed', String(isOn));
      button.title = isOn ? '關掉子母畫面' : '子母畫面：把辦公室浮在最上層';
      button.setAttribute('aria-label', button.title);
    };
    button.addEventListener('click', () => setSwitch({ name: 'officeWindow', isOn: !state.switches.officeWindow }));
    listeners.push(show);
    show();
    window.__paTopbar.add({ button, order: 0, label: '子母畫面' });
  };

  window.__paOfficeFun = Object.freeze({
    commands,
    settings: () => state.settings,
    saveSettings,
    isOn: (name) => state.switches[name],
    EFFECT_KINDS,
    effectKind: () => readItem(EFFECT_KEY) ?? EFFECT_KINDS[0].id,
    setEffectKind: (id) => localStorage.setItem(EFFECT_KEY, id),
    setSwitch,
    festivalNow,
    todayTally,
    throwPlane,
    onChange: (listener) => listeners.push(listener),
  });

  const start = () => {
    document.head.append(Object.assign(document.createElement('style'), { textContent: STYLE + WINDOW_BUTTON_STYLE }));
    addWindowButton();
    window.addEventListener('storage', ({ key }) => (key === SETTINGS_KEY || Object.values(SWITCH_KEYS).includes(key)) && refresh());
    window.__paPowerSave?.onChange((isOn) => isOn && dropBubble());
    window.__pixelAgents?.onMessage(onMessage);
    watchLights();
    markRoot();
    scheduleAll();
  };
  // 接口（window.__pixelAgents）是前端的程式建立的：等整頁載入完
  if (document.readyState === 'complete') start();
  else window.addEventListener('load', start, { once: true });
})();
