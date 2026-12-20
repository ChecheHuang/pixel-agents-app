// 連結對話：把兩個小程式開的 agent 連起來，任何一邊做完一輪，最後的回覆就自動轉給另一邊（Rust 的 agent_relay），不用使用者轉貼。
// 入口是頭像卡片右鍵的「🔗 連結對話…」（agent-handoff.js 的選單呼叫 menuItemsFor）；建立連結時使用者看過說明並按了「連結」，之後每一輪不再確認。
// 防止兩邊無限互相觸發：連續由轉送觸發的輪數到 MAX_CHAIN_ROUNDS 就中斷連結；使用者自己對其中一邊說了話（那一輪不是轉送觸發的）就重新算。
// 連結只存在頁面記憶體裡，重新整理或重開小程式就沒了（不會在背景留下會自己跑的東西）。
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const MAX_CHAIN_ROUNDS = 6;

  const app = () => window.__pixelAgentsApp;
  const ui = () => window.__paUi;
  const nameOf = (agentId) => app().agentNameOf?.(agentId) || app().titleOf?.(agentId) || `Agent ${agentId}`;

  // pairs: [{ a, b, rounds }]；running＝這一輪已經開始跑的 agent；driven＝這一輪是被轉送觸發的 agent
  const state = { pairs: [], running: new Set(), driven: new Set(), relaying: new Set() };

  const pairOf = (agentId) => state.pairs.find(({ a, b }) => a === agentId || b === agentId) ?? null;
  const peerOf = (agentId) => {
    const pair = pairOf(agentId);
    return pair ? (pair.a === agentId ? pair.b : pair.a) : null;
  };
  const unlink = (agentId) => {
    state.pairs = state.pairs.filter(({ a, b }) => a !== agentId && b !== agentId);
  };
  const setRounds = (agentId, rounds) => {
    state.pairs = state.pairs.map((pair) => (pair.a === agentId || pair.b === agentId ? { ...pair, rounds } : pair));
  };

  const stop = ({ agentId, title, lines }) => {
    unlink(agentId);
    ui().notice({ title, lines });
  };

  const relay = async (from) => {
    const pair = pairOf(from);
    if (!pair || state.relaying.has(from)) return;
    const to = peerOf(from);
    const isDriven = state.driven.delete(from);
    const chain = isDriven ? pair.rounds : 0;
    if (chain >= MAX_CHAIN_ROUNDS) {
      stop({ agentId: from, title: '連結對話先暫停了', lines: [`「${nameOf(from)}」和「${nameOf(to)}」已經連續自動來回 ${MAX_CHAIN_ROUNDS} 輪，連結已中斷。要繼續請看過內容後再連結一次。`] });
      return;
    }
    state.relaying.add(from);
    try {
      const isSent = await invoke('agent_relay', { from, fromName: nameOf(from), to });
      if (!isSent) {
        // 回覆是空的或說「結束」：不轉，這一輪對話就停在這裡
        state.driven.delete(to);
        return;
      }
      state.driven.add(to);
      setRounds(from, chain + 1);
    } catch (error) {
      stop({ agentId: from, title: '連結對話中斷了', lines: [`「${nameOf(from)}」的回覆沒能轉給「${nameOf(to)}」：${String(error?.message ?? error)}`] });
    } finally {
      state.relaying.delete(from);
    }
  };

  // 一輪的開始與結束（agent-handoff.js 也是看這個訊息）：active＝開始跑，waiting＝做完這一輪
  const onAgentStatus = (message) => {
    if (message.type !== 'agentStatus') return;
    const agentId = Number(message.id);
    // 關掉的 agent 不會再有狀態：配對、進行中的旗標留著的話，另一邊的卡片會一直顯示「⇄」
    const liveIds = new Set(app().terminalState?.().agentIds ?? []);
    if (liveIds.size > 0) {
      state.pairs = state.pairs.filter(({ a, b }) => liveIds.has(a) && liveIds.has(b));
      [state.running, state.driven, state.relaying].forEach((set) => [...set].filter((id) => !liveIds.has(id)).forEach((id) => set.delete(id)));
    }
    if (message.status === 'active') {
      state.running.add(agentId);
      return;
    }
    if (message.status === 'waiting' && state.running.delete(agentId)) relay(agentId);
  };

  const link = async ({ from, to }) => {
    if (pairOf(from) || pairOf(to)) {
      ui().notice({ title: '已經在連結中', lines: ['一個 agent 一次只能連結一個對象，先取消原本的連結。'] });
      return;
    }
    const isConfirmed = await ui().confirm({
      title: `連結「${nameOf(from)}」和「${nameOf(to)}」嗎？`,
      lines: [
        '連結後，其中一邊做完一輪，最後的回覆會自動送進另一邊的終端機（接收的 Claude 看得到來源），不再逐則確認。',
        `連續自動來回 ${MAX_CHAIN_ROUNDS} 輪會自動中斷；你自己對其中一邊說話會重新計算。卡片右鍵可以隨時取消。`,
      ],
      okText: '連結',
    });
    if (!isConfirmed) return;
    state.pairs = [...state.pairs, { a: from, b: to, rounds: 0 }];
  };

  // 頭像卡片右鍵選單的項目（agent-handoff.js 加進去）。pick 是 agent-handoff.js 的選對象選單
  const menuItemsFor = (agentId, { x, y } = { x: 0, y: 0 }) => {
    const peer = peerOf(agentId);
    if (peer !== null) {
      return [{ text: `🔗 取消與「${nameOf(peer)}」的連結對話`, onClick: () => unlink(agentId) }];
    }
    return [
      {
        text: '🔗 連結對話…',
        title: '跟另一個 agent 連起來，每一輪的回覆自動轉給對方',
        onClick: () => window.__paAgentPick?.({ from: agentId, x, y, title: `「${nameOf(agentId)}」連結對話…`, onPick: (to) => link({ from: agentId, to }) }),
      },
    ];
  };

  window.__paChatLink = { menuItemsFor, peerOf };

  const start = () => app().onServerMessage(onAgentStatus);
  if (document.head) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
