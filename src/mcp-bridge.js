// 把頁面裡的 agent 名字同步給小程式（寫成檔案），Claude Desktop 用的 pixel-agents-mcp 才讀得到。
// 名字只存在頁面 localStorage（key 是 sessionId 或這一輪的暫時 key），換算成 server 的 agentId 再送，
// MCP 那邊直接用 agentId 對。狀態（工作中、等你回答）MCP 自己從 server 讀，不經過這裡。
// 要排在 agent-info.js 後面（用到它的 keyOf）
(() => {
  if (location.hostname !== '127.0.0.1') return;
  const invoke = window.__TAURI_INTERNALS__?.invoke;
  if (!invoke) return;

  const NAMES_KEY = 'pixel-agents-app:agent-names';
  const SYNC_INTERVAL_MS = 2000;
  const AGENT_MESSAGES = ['existingAgents', 'agentCreated', 'agentClosed'];

  // server 目前有哪些 agent：existingAgents 是整份清單（每次頁面連上都會重送），其餘是增減
  const agentIds = new Set();
  const applyMessage = (message) => {
    if (message.type === 'existingAgents') {
      agentIds.clear();
      (message.agents ?? []).forEach((id) => agentIds.add(id));
    }
    if (message.type === 'agentCreated') agentIds.add(message.id);
    if (message.type === 'agentClosed') agentIds.delete(message.id);
  };

  const TERMINAL_SOCKET_PATH = '/terminal/';
  const onSocketMessage = (event) => {
    // 訊息很多，先用字串篩掉不相干的再 parse
    if (typeof event.data !== 'string' || !AGENT_MESSAGES.some((type) => event.data.includes(type))) return;
    const message = (() => {
      try {
        return JSON.parse(event.data);
      } catch {
        return null;
      }
    })();
    if (message && AGENT_MESSAGES.includes(message.type)) applyMessage(message);
  };

  const NativeWebSocket = window.WebSocket;
  window.WebSocket = class extends NativeWebSocket {
    constructor(...args) {
      super(...args);
      // 終端機連線（/terminal/<id>）只有輸出，量很大；agent 增減的訊息都在主連線上
      if (String(args[0]).includes(TERMINAL_SOCKET_PATH)) return;
      this.addEventListener('message', onSocketMessage);
    }
  };

  const readNames = () => {
    try {
      return JSON.parse(localStorage.getItem(NAMES_KEY) ?? '{}');
    } catch {
      return {};
    }
  };

  const namesByAgent = () => {
    const app = window.__pixelAgentsApp;
    if (!app?.keyOf) return null;
    const names = readNames();
    return Object.fromEntries(
      [...agentIds].map((id) => [id, names[app.keyOf(id)]]).filter(([, name]) => typeof name === 'string' && name),
    );
  };

  // 上次送出的內容；沒變就不送，第一次一定送（清掉上一輪留下的舊名字）
  const state = { lastSent: null };
  const sync = async () => {
    const names = namesByAgent();
    if (!names) return;
    const serialized = JSON.stringify(names);
    if (serialized === state.lastSent) return;
    state.lastSent = serialized;
    try {
      await invoke('sync_agent_names', { names });
    } catch (error) {
      // 寫檔失敗只影響 Claude Desktop 看到的名字；下次再試
      state.lastSent = null;
      console.warn('[mcp-bridge] 同步 agent 名字失敗', error);
    }
  };

  setInterval(sync, SYNC_INTERVAL_MS);
})();
