// 各模組共用的 agent 資訊，掛在 window.__pixelAgentsApp：
// - sessionId：server 的 agent 訊息不帶 sessionId，只有對話清單（conversationsLoaded）有 agentId ↔ sessionId，
//   所以包一層 WebSocket 順便讀；agentId 每次重開 server 會重編，名字、背景要用 sessionId 存才留得住
// - 終端機面板正在顯示哪個 agent、哪些 agent 有終端機（小程式自己開的）
// - 每個 agent 在頭像欄的卡片畫布
// - 送訊息給 server、聽 server 的回覆（例如拖資料夾進來時的 saveDirectory，見 file-drop.js）
// 這支要排在其他啟動腳本前面，WebSocket 才包得到
//
// 資料來源有兩條：
// - 自己 fork 的 pixel-agents 有正式接口 window.__pixelAgents（狀態、server 訊息、送訊息）：有就用它
// - 官方版沒有接口：退回包 WebSocket 讀訊息、從 React 內部結構讀狀態（升級 pixel-agents 時容易壞的就是這條）
// 測試：node --test src/agent-info.test.js（純計算在最前面，Node 裡只匯出它們）
(() => {
  // ---- 純計算 ----
  const SESSION_KEY_PREFIX = 'session:';
  // 同一個 agent /clear 換了 session：以 session 為 key 記的值搬到新的。用搬的，跟名字一樣（crates/server 的 display_names.rs）：
  // 舊對話之後被接回來時是另一個 agent。新 session 已經有值就不動
  const withSessionMoved = ({ store, from, to }) => {
    const fromKey = `${SESSION_KEY_PREFIX}${from}`;
    const toKey = `${SESSION_KEY_PREFIX}${to}`;
    if (!(fromKey in store) || toKey in store) return store;
    const { [fromKey]: value, ...rest } = store;
    return { ...rest, [toKey]: value };
  };
  if (typeof module === 'object' && module.exports) {
    module.exports = { withSessionMoved };
    return;
  }

  const CONVERSATIONS_MESSAGE = 'conversationsLoaded';
  // agent /clear 或 /resume 換了 session（crates/server 的 on_session_clear）：對話清單要過一下才會更新，這則馬上就到
  const SESSION_CHANGED_MESSAGE = 'agentSessionChanged';

  const sessions = new Map();
  // agentId → 剛換掉的 session：換的當下可能還有一份「換之前」查的對話清單在路上，不能被它改回舊的
  const retiredSessions = new Map();
  const titles = new Map();
  // 對話清單裡 agent 那一筆所在的資料夾（清單上顯示的名稱）：外部 agent 的資料夾只能從這裡知道
  const conversationFolders = new Map();
  const listeners = new Set();

  const readConversations = (message) =>
    (message.directories ?? [])
      .flatMap((directory) => directory.conversations ?? [])
      .filter((conversation) => conversation.agentId != null && conversation.sessionId);

  // agent 的工作資料夾：server 只告訴我們資料夾「名字」（agentCreated、existingAgents），
  // 名字對應的路徑要查資料夾清單（directoriesLoaded、conversationsLoaded）。Git 面板靠這個知道要查哪個 repo
  const directoryNames = new Map();
  // agentId → 工作資料夾的路徑（server 給的，只有工坊開的 agent 有）。資料夾會同名，能用這個就不用名稱反查
  const launchPaths = new Map();
  const directoryPaths = new Map();
  // 路徑 → server 給的整筆資料夾設定（改名時要原樣帶回角色設定，見 renameDirectory）
  const directoryEntries = new Map();
  // 已經不在硬碟上的資料夾（只有對話清單會帶這個標記）
  const missingFolders = new Set();
  // 路徑 → 那個資料夾最新一段對話的時間（毫秒）
  const latestConversations = new Map();
  const pathKey = (path) => String(path ?? '').replaceAll('\\', '/').replace(/\/+$/, '').toLowerCase();
  const DIRECTORY_MESSAGES = ['agentCreated', 'existingAgents', 'directoriesLoaded'];
  const rememberDirectories = ({ directories, isComplete }) =>
    (directories ?? [])
      .filter(({ name, path }) => name && path)
      .forEach(({ conversations: _conversations, ...directory }) => {
        directoryPaths.set(directory.name, directory.path);
        // 對話清單帶的資料夾沒有角色設定：跟原本的合併，不要蓋掉。資料夾清單是完整的：整筆換掉，清空的角色才不會又存回去
        const known = isComplete ? null : directoryEntries.get(pathKey(directory.path));
        directoryEntries.set(pathKey(directory.path), { ...known, ...directory });
      });
  const onDirectoryMessage = (message) => {
    // 重新連上 server（可能重開過、agentId 重編）：上一輪記的不算數
    if (message.type === 'existingAgents') retiredSessions.clear();
    if (message.type === 'agentCreated' && message.directoryName) directoryNames.set(message.id, message.directoryName);
    if (message.type === 'agentCreated' && message.directoryPath) launchPaths.set(message.id, message.directoryPath);
    if (message.type === 'existingAgents')
      Object.entries(message.directoryNames ?? {}).forEach(([agentId, name]) => directoryNames.set(Number(agentId), name));
    if (message.type === 'existingAgents') Object.entries(message.directoryPaths ?? {}).forEach(([agentId, path]) => launchPaths.set(Number(agentId), path));
    if (message.type === 'directoriesLoaded') rememberDirectories({ directories: message.directories, isComplete: true });
  };

  // pixel-agents 的正式接口；官方版沒有，維持 null。
  // 這支比頁面的程式早跑，接口那時還不存在，所以攔「它被設定的那一刻」：比 server 的第一則訊息早，不會漏接
  const extension = { api: null };
  const UI_MESSAGES = [CONVERSATIONS_MESSAGE, SESSION_CHANGED_MESSAGE, ...DIRECTORY_MESSAGES];
  Object.defineProperty(window, '__pixelAgents', {
    configurable: true,
    get: () => extension.api,
    set: (api) => {
      extension.api = api;
      api.onMessage((message) => {
        onInfoMessage(message);
        serverListeners.forEach((listener) => listener(message));
        // 對話清單、資料夾清單不在接口的狀態裡，收到這些訊息時畫面也會變
        if (UI_MESSAGES.includes(message.type)) window.__paUiChanged?.();
      });
      // 狀態變了（agent 增減、切換、狀態燈、用量）：跟著畫面走的工作這時才需要重做（ticker.js 的 __paOnUiChange）
      api.subscribe(() => window.__paUiChanged?.());
    },
  });

  const onSocketMessage = (event) => {
    // 有接口時訊息從接口來，這裡再處理一次就重複了
    if (extension.api) return;
    // 訊息很多，先用字串篩掉不相干的再 parse
    if (typeof event.data !== 'string') return;
    const isDirectoryMessage = DIRECTORY_MESSAGES.some((type) => event.data.includes(`"${type}"`));
    if (!isDirectoryMessage && !event.data.includes(CONVERSATIONS_MESSAGE) && !event.data.includes(SESSION_CHANGED_MESSAGE)) return;
    const message = (() => {
      try {
        return JSON.parse(event.data);
      } catch {
        return null;
      }
    })();
    if (message) onInfoMessage(message);
  };

  const onSessionChanged = ({ agentId, previousSessionId, sessionId, cleared }) => {
    retiredSessions.set(agentId, previousSessionId);
    sessions.set(agentId, sessionId);
    listeners.forEach((listener) => listener({ moved: cleared ? { from: previousSessionId, to: sessionId } : null }));
  };

  // 從 server 的訊息記下 agent 的資料夾與 sessionId
  const onInfoMessage = (message) => {
    if (DIRECTORY_MESSAGES.includes(message.type)) onDirectoryMessage(message);
    if (message.type === SESSION_CHANGED_MESSAGE) return onSessionChanged(message);
    if (message.type !== CONVERSATIONS_MESSAGE) return;
    rememberDirectories({ directories: message.directories, isComplete: false });
    missingFolders.clear();
    (message.directories ?? [])
      .filter(({ conversations }) => conversations?.length > 0)
      .forEach(({ path, conversations }) => latestConversations.set(pathKey(path), Math.max(...conversations.map(({ updatedAt }) => updatedAt ?? 0))));
    (message.directories ?? []).filter(({ missing }) => missing).forEach(({ path }) => missingFolders.add(pathKey(path)));
    (message.directories ?? []).forEach((directory) =>
      (directory.conversations ?? []).filter(({ agentId }) => agentId != null).forEach(({ agentId }) => conversationFolders.set(agentId, directory.name)),
    );
    const conversations = readConversations(message);
    conversations.forEach(({ agentId, title }) => title && titles.set(agentId, title));
    const found = conversations.filter(({ agentId, sessionId }) => sessions.get(agentId) !== sessionId && retiredSessions.get(agentId) !== sessionId);
    found.forEach(({ agentId, sessionId }) => sessions.set(agentId, sessionId));
    if (found.length > 0) listeners.forEach((listener) => listener({ moved: null }));
  };

  // 主連線（終端機各自另開 /terminal/<id> 的連線，不算）；斷線重連會換新的，記最新那條
  const TERMINAL_SOCKET_PATH = '/terminal/';
  const mainSocket = { current: null };
  const serverListeners = new Set();
  const notifyServerListeners = (event) => {
    if (extension.api || serverListeners.size === 0 || typeof event.data !== 'string') return;
    const message = (() => {
      try {
        return JSON.parse(event.data);
      } catch {
        return null;
      }
    })();
    if (message) serverListeners.forEach((listener) => listener(message));
  };

  const NativeWebSocket = window.WebSocket;
  window.WebSocket = class extends NativeWebSocket {
    constructor(...args) {
      super(...args);
      // 終端機連線只有輸出，量很大；要看的訊息都在主連線上，不必每則都過一遍
      if (String(args[0]).includes(TERMINAL_SOCKET_PATH)) return;
      this.addEventListener('message', onSocketMessage);
      mainSocket.current = this;
      this.addEventListener('message', notifyServerListeners);
    }
  };
  const sendToServer = (message) => {
    if (extension.api) return extension.api.send(message);
    const socket = mainSocket.current;
    if (socket?.readyState !== NativeWebSocket.OPEN) throw new Error('還沒連上 server');
    socket.send(JSON.stringify(message));
  };
  // 回傳取消訂閱的函式
  const onServerMessage = (listener) => {
    serverListeners.add(listener);
    return () => serverListeners.delete(listener);
  };

  // 改專案（資料夾）的顯示名稱：pixel-agents 的 saveDirectory 帶 previousPath 就是編輯既有的；名稱空白時 server 會用資料夾原名。
  // 只改清單裡的名稱，硬碟上的資料夾不動。server 只在 agent 建立時記下資料夾名稱，所以跑著的 agent 這裡自己換成新名稱
  const RENAME_WAIT_MS = 5000;
  const renameDirectory = ({ path, name }) => updateDirectory({ path, changes: { name } });
  // 改既有資料夾的設定：沒提到的欄位沿用原本的（標籤由 server 沿用，見 crates/server 的 directories.rs）
  const updateDirectory = ({ path, changes }) =>
    new Promise((resolve, reject) => {
      const entry = directoryEntries.get(pathKey(path));
      const oldName = entry?.name ?? null;
      const finish = (settle) => {
        clearTimeout(timer);
        stop();
        settle();
      };
      const timer = setTimeout(() => finish(() => reject(new Error('server 沒有回應'))), RENAME_WAIT_MS);
      const stop = onServerMessage((message) => {
        if (message.type === 'directoryRejected' && pathKey(message.path) === pathKey(path)) return finish(() => reject(new Error(message.reason ?? '被拒絕')));
        if (message.type !== 'directorySaved' || pathKey(message.directory?.path) !== pathKey(path)) return;
        const newName = message.directory.name;
        [...directoryNames].filter(([, current]) => current === oldName).forEach(([agentId]) => directoryNames.set(agentId, newName));
        rememberDirectories({ directories: [message.directory], isComplete: true });
        finish(() => resolve(newName));
      });
      try {
        sendToServer({ type: 'saveDirectory', name: oldName ?? '', path, previousPath: path, characters: entry?.characters, characterOrder: entry?.characterOrder, ...changes });
      } catch (error) {
        finish(() => reject(error));
      }
    });

  // agentIds＝有終端機的 agent，shownAgentId＝正在顯示的；接口在頁面的程式載入前還拿不到，那時是空的
  const terminalState = () => {
    const state = extension.api?.getState();
    return { agentIds: state?.terminalAgentIds ?? [], shownAgentId: state?.shownAgentId ?? null };
  };

  // 頭像欄：前端標了 pa-col-cards（frontend 的 AgentCardBar），卡片依 agentIds 順序排在最前面
  const avatarColumn = () => document.querySelector('.pa-col-cards');
  // 卡片的順序
  const cardAgentIds = () => extension.api?.getState()?.cardAgentIds ?? null;
  const cardOf = (agentId) => {
    const column = avatarColumn();
    const index = cardAgentIds()?.indexOf(agentId) ?? -1;
    return index >= 0 ? (column?.children[index] ?? null) : null;
  };
  const agentOfCard = (cardEl) => {
    const column = avatarColumn();
    const agentIds = cardAgentIds();
    const index = column && cardEl ? [...column.children].indexOf(cardEl) : -1;
    return agentIds && index >= 0 && index < agentIds.length ? agentIds[index] : null;
  };

  // 重開小程式＝server 重開、agentId 重新編號，上一輪的暫時 key 會對錯人，所以暫時 key 帶這一輪的 id。
  // sessionStorage 重新整理頁面還在、重開程式就清空，剛好拿來記「這一輪」
  const RUN_KEY = 'pixel-agents-app:run';
  const runId = sessionStorage.getItem(RUN_KEY) ?? String(Date.now());
  sessionStorage.setItem(RUN_KEY, runId);
  const TEMP_PREFIX = `agent:${runId}:`;
  const dropStaleTempKeys = (store) =>
    Object.fromEntries(Object.entries(store).filter(([key]) => !key.startsWith('agent:') || key.startsWith(TEMP_PREFIX)));

  // 把用暫時 key 存的值搬到 session:<sessionId>；session 那邊已經有值就以它為準
  const adoptTempKeys = (store) =>
    [...sessions].reduce((next, [agentId, sessionId]) => {
      const temp = `${TEMP_PREFIX}${agentId}`;
      if (!(temp in next)) return next;
      const { [temp]: value, ...rest } = next;
      const sessionKey = `${SESSION_KEY_PREFIX}${sessionId}`;
      return sessionKey in rest ? rest : { ...rest, [sessionKey]: value };
    }, store);

  // onSessionsChange 的監聽者用它更新自己以 keyOf 為 key 的資料：/clear 的搬到新 session，暫時 key 的換成 session key
  const rekeyStore = ({ store, moved }) => adoptTempKeys(moved ? withSessionMoved({ store, ...moved }) : store);

  // 代替使用者把話送給 Claude（貼上＋Enter）之前先呼叫：Claude 結束後同一個終端機會變回一般的 shell，
  // 送進去會被當成指令執行。已經結束就丟錯誤，訊息直接給使用者看；問不到就照原樣送
  const ensureClaude = async (agentId) => {
    const hasEnded = await window.__TAURI_INTERNALS__?.invoke('claude_has_ended', { agentId }).catch(() => false);
    if (hasEnded) throw new Error('這個 Claude 已經結束，現在是一般終端機，沒有送出。在終端機打 claude 重新開始後再送');
  };

  window.__pixelAgentsApp = {
    ensureClaude,
    rekeyStore,
    dropStaleTempKeys,
    sessionOf: (agentId) => sessions.get(agentId) ?? null,
    titleOf: (agentId) => titles.get(agentId) ?? null,
    conversationFolderOf: (agentId) => conversationFolders.get(agentId) ?? null,
    // 還沒拿到 sessionId 時先用「這一輪＋agentId」當暫時的 key，拿到後由使用端搬過去
    keyOf: (agentId) => (sessions.has(agentId) ? `${SESSION_KEY_PREFIX}${sessions.get(agentId)}` : `${TEMP_PREFIX}${agentId}`),
    // agent 的 session 知道了或換了；listener 收到 { moved }：/clear 時是 { from, to }，其他是 null（見 rekeyStore）
    onSessionsChange: (listener) => listeners.add(listener),
    // 這個 agent 的工作資料夾路徑；對不到（還沒收到資料夾清單、或資料夾不在清單裡）回 null
    directoryOf: (agentId) => launchPaths.get(agentId) ?? directoryPaths.get(directoryNames.get(agentId)) ?? null,
    // 工作資料夾的名稱（最後一段）；外部 agent 不一定對得到路徑，但名稱一定有
    directoryNameOf: (agentId) => directoryNames.get(agentId) ?? null,
    // 專案（資料夾）目前的顯示名稱；不在清單裡回 null
    directoryLabelOf: (path) => directoryEntries.get(pathKey(path))?.name ?? null,
    // 這個資料夾最後一次用是什麼時候（毫秒，沒用過是 0）。server 從 0.10.20 才開始記開 agent 的時間，以前的看對話
    folderUsedAt: (directory) => directory.lastUsed ?? latestConversations.get(pathKey(directory.path)) ?? 0,
    isFolderMissing: (path) => missingFolders.has(pathKey(path)),
    renameDirectory,
    updateDirectory,
    terminalState,
    avatarColumn,
    cardOf,
    cardCanvasOf: (agentId) => cardOf(agentId)?.querySelector('canvas') ?? null,
    agentOfCard,
    sendToServer,
    onServerMessage,
  };
})();
