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
(() => {
  const RESIZE_HANDLE = '[title="Drag to resize"], [title="拖曳調整大小"]';
  const MAX_FIBER_DEPTH = 12;
  const CONVERSATIONS_MESSAGE = 'conversationsLoaded';

  const sessions = new Map();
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
  const directoryPaths = new Map();
  // 路徑 → server 給的整筆資料夾設定（改名時要原樣帶回角色設定，見 renameDirectory）
  const directoryEntries = new Map();
  const pathKey = (path) => String(path ?? '').replaceAll('\\', '/').replace(/\/+$/, '').toLowerCase();
  const DIRECTORY_MESSAGES = ['agentCreated', 'existingAgents', 'directoriesLoaded'];
  const rememberDirectories = (directories) =>
    (directories ?? [])
      .filter(({ name, path }) => name && path)
      .forEach(({ conversations: _conversations, ...directory }) => {
        directoryPaths.set(directory.name, directory.path);
        // 對話清單帶的資料夾不一定有角色設定：跟原本的合併，不要蓋掉
        directoryEntries.set(pathKey(directory.path), { ...directoryEntries.get(pathKey(directory.path)), ...directory });
      });
  const onDirectoryMessage = (message) => {
    if (message.type === 'agentCreated' && message.directoryName) directoryNames.set(message.id, message.directoryName);
    if (message.type === 'existingAgents')
      Object.entries(message.directoryNames ?? {}).forEach(([agentId, name]) => directoryNames.set(Number(agentId), name));
    if (message.type === 'directoriesLoaded') rememberDirectories(message.directories);
  };

  // pixel-agents 的正式接口；官方版沒有，維持 null。
  // 這支比頁面的程式早跑，接口那時還不存在，所以攔「它被設定的那一刻」：比 server 的第一則訊息早，不會漏接
  const extension = { api: null };
  const UI_MESSAGES = [CONVERSATIONS_MESSAGE, ...DIRECTORY_MESSAGES];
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
    if (!isDirectoryMessage && !event.data.includes(CONVERSATIONS_MESSAGE)) return;
    const message = (() => {
      try {
        return JSON.parse(event.data);
      } catch {
        return null;
      }
    })();
    if (message) onInfoMessage(message);
  };

  // 從 server 的訊息記下 agent 的資料夾與 sessionId
  const onInfoMessage = (message) => {
    if (DIRECTORY_MESSAGES.includes(message.type)) onDirectoryMessage(message);
    if (message.type !== CONVERSATIONS_MESSAGE) return;
    rememberDirectories(message.directories);
    (message.directories ?? []).forEach((directory) =>
      (directory.conversations ?? []).filter(({ agentId }) => agentId != null).forEach(({ agentId }) => conversationFolders.set(agentId, directory.name)),
    );
    const conversations = readConversations(message);
    conversations.forEach(({ agentId, title }) => title && titles.set(agentId, title));
    const found = conversations.filter(({ agentId, sessionId }) => sessions.get(agentId) !== sessionId);
    found.forEach(({ agentId, sessionId }) => sessions.set(agentId, sessionId));
    if (found.length > 0) listeners.forEach((listener) => listener());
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
  const renameDirectory = ({ path, name }) =>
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
        rememberDirectories([message.directory]);
        finish(() => resolve(newName));
      });
      try {
        sendToServer({ type: 'saveDirectory', name, path, previousPath: path, characters: entry?.characters, characterOrder: entry?.characterOrder });
      } catch (error) {
        finish(() => reject(error));
      }
    });

  // DOM 節點上掛的 fiber 不一定是「目前」那棵樹：React 每次更新在兩份 fiber 間交替，舊的那份 props 是過期的。
  // 照 React 的 findCurrentFiberUsingSlowPath（React DevTools 也用這個）往上比對兩份，走到根再看哪份是 current。
  // 這是逐步比對 fiber 指標的演算法，用迴圈與可變變數照原樣寫，比較好跟原始碼對照
  const childrenOf = (parent) => {
    const list = [];
    for (let child = parent?.child ?? null; child; child = child.sibling) list.push(child);
    return list;
  };
  const currentFiber = (fiber) => {
    const alternate = fiber.alternate;
    if (!alternate) return fiber;
    let a = fiber;
    let b = alternate;
    for (;;) {
      const parentA = a.return;
      if (!parentA) break;
      const parentB = parentA.alternate;
      if (!parentB) {
        if (!parentA.return) break;
        a = b = parentA.return;
        continue;
      }
      // 兩份父節點共用同一串子節點：看 a、b 誰在裡面
      if (parentA.child === parentB.child) {
        const children = childrenOf(parentA);
        if (children.includes(a)) return fiber;
        if (children.includes(b)) return alternate;
        return fiber;
      }
      if (a.return !== b.return) {
        a = parentA;
        b = parentB;
        continue;
      }
      // 同一個 return：看 a、b 掛在哪一份父節點底下，掛在 parentA 的那個往 parentA 走
      const childrenA = childrenOf(parentA);
      const childrenB = childrenOf(parentB);
      const [nextA, nextB] = childrenA.includes(a)
        ? [parentA, parentB]
        : childrenA.includes(b)
          ? [parentB, parentA]
          : childrenB.includes(a)
            ? [parentB, parentA]
            : [parentA, parentB];
      a = nextA;
      b = nextB;
    }
    return a.stateNode?.current === a ? fiber : alternate;
  };
  const fiberOf = (el) => {
    const fiber = el?.[Object.keys(el).find((k) => k.startsWith('__reactFiber$'))];
    return fiber ? currentFiber(fiber) : null;
  };

  const findProps = (fiber, isMatch, depth = 0) =>
    !fiber || depth > MAX_FIBER_DEPTH
      ? null
      : isMatch(fiber.memoizedProps) ? fiber.memoizedProps : findProps(fiber.child, isMatch, depth + 1);

  // 終端機面板元件：agentIds＝有終端機的 agent，shownAgentId＝正在顯示的
  const terminalState = () => {
    if (extension.api) {
      const state = extension.api.getState();
      return { agentIds: state?.terminalAgentIds ?? [], shownAgentId: state?.shownAgentId ?? null };
    }
    const area = document.querySelector(RESIZE_HANDLE)?.nextElementSibling;
    const props = findProps(fiberOf(area)?.child, (p) => Array.isArray(p?.agentIds) && 'shownAgentId' in p);
    return { agentIds: props?.agentIds ?? [], shownAgentId: props?.shownAgentId ?? null };
  };

  // 頭像欄：版面根節點的第 3 欄，卡片依 agentIds 順序排在最前面
  // 終端機畫面從拖曳把手往上找；辦公室畫面沒有把手，改用 layout.js 標的版面根節點的第 3 欄（頭像列）
  const avatarColumn = () =>
    document.querySelector(RESIZE_HANDLE)?.parentElement?.parentElement?.parentElement?.parentElement?.children[2] ??
    document.querySelector('.pa-avatars-left > :nth-child(3)') ??
    null;
  // 卡片的順序：有接口直接問，沒有就從卡片列元件的 props 讀
  const cardAgentIds = (cardEl) => {
    if (extension.api) return extension.api.getState()?.cardAgentIds ?? null;
    return cardEl ? (findPropsUp(fiberOf(cardEl), (p) => Array.isArray(p?.agentIds) && 'onSelect' in p)?.agentIds ?? null) : null;
  };
  const cardOf = (agentId) => {
    const column = avatarColumn();
    const index = cardAgentIds(column?.children[0])?.indexOf(agentId) ?? -1;
    return index >= 0 ? (column?.children[index] ?? null) : null;
  };
  const findPropsUp = (fiber, isMatch, depth = 0) =>
    !fiber || depth > MAX_FIBER_DEPTH ? null : isMatch(fiber.memoizedProps) ? fiber.memoizedProps : findPropsUp(fiber.return, isMatch, depth + 1);
  const agentOfCard = (cardEl) => {
    const column = avatarColumn();
    const agentIds = cardAgentIds(cardEl);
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
      const sessionKey = `session:${sessionId}`;
      return sessionKey in rest ? rest : { ...rest, [sessionKey]: value };
    }, store);

  window.__pixelAgentsApp = {
    fiberOf,
    adoptTempKeys,
    dropStaleTempKeys,
    sessionOf: (agentId) => sessions.get(agentId) ?? null,
    titleOf: (agentId) => titles.get(agentId) ?? null,
    conversationFolderOf: (agentId) => conversationFolders.get(agentId) ?? null,
    // 還沒拿到 sessionId 時先用「這一輪＋agentId」當暫時的 key，拿到後由使用端搬過去
    keyOf: (agentId) => (sessions.has(agentId) ? `session:${sessions.get(agentId)}` : `${TEMP_PREFIX}${agentId}`),
    onSessionsChange: (listener) => listeners.add(listener),
    // 這個 agent 的工作資料夾路徑；對不到（還沒收到資料夾清單、或資料夾不在清單裡）回 null
    directoryOf: (agentId) => directoryPaths.get(directoryNames.get(agentId)) ?? null,
    // 工作資料夾的名稱（最後一段）；外部 agent 不一定對得到路徑，但名稱一定有
    directoryNameOf: (agentId) => directoryNames.get(agentId) ?? null,
    // 專案（資料夾）目前的顯示名稱；不在清單裡回 null
    directoryLabelOf: (path) => directoryEntries.get(pathKey(path))?.name ?? null,
    renameDirectory,
    terminalState,
    avatarColumn,
    cardOf,
    cardCanvasOf: (agentId) => cardOf(agentId)?.querySelector('canvas') ?? null,
    agentOfCard,
    sendToServer,
    onServerMessage,
  };
})();
