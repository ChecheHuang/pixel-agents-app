// /ws 主連線的錄製工具：連線、送訊息、等回應、切出「這一步收到了什麼」。
// 等待一律以事件為準（等到某種訊息出現、或 server 對 requestDiagnostics 回覆），
// 只有「確認什麼都沒有再來」時才用靜默時間。
import crypto from 'node:crypto';

import { connectWs } from './ws.mjs';

/** 等一則預期的訊息最多等多久。平常幾十毫秒就到；機器同時在編譯時，光是 server 執行一次 hook 程式就看過超過 15 秒 */
const DEFAULT_WAIT_MS = 30_000;
/** 「確認沒有後續訊息」時要安靜多久；server 端最慢的延遲是 TOOL_DONE_DELAY_MS 300ms */
export const QUIET_MS = 800;

/** 每條連線上「當成柵欄用的 agentDiagnostics 回覆」：錄製時要濾掉 */
const barrierReplies = new WeakMap();

/** 開一條 /ws；預設帶 token（跟工坊的頁面、MCP 一樣），不帶 Origin */
export async function openOffice({ server, token = server.token, host, origin, withToken = true }) {
  const query = withToken ? `?token=${encodeURIComponent(token)}` : '';
  const conn = await connectWs({ port: server.port, path: `/ws${query}`, host, origin });
  barrierReplies.set(conn, new Set());
  // 記下送了幾次 requestDiagnostics：回覆沒有編號，只能靠「第幾則」對上是哪一次的回覆
  conn.diagnosticsRequested = 0;
  const send = conn.send;
  conn.send = (value) => {
    if (value?.type === 'requestDiagnostics') conn.diagnosticsRequested++;
    send(value);
  };
  return conn;
}

/** 目前收到幾則：之後用 since() 切出這之後的訊息 */
export function mark(conn) {
  return conn.messages.length;
}

/** 從 mark 之後收到的訊息（不含柵欄回覆） */
export function since(conn, from) {
  const replies = barrierReplies.get(conn) ?? new Set();
  return conn.messages.slice(from).filter((message) => !replies.has(message));
}

/** 等到 from 之後出現符合條件的訊息；逾時就丟錯（錯誤訊息附上已收到的型別，方便除錯） */
export function waitFor(conn, predicate, { from = 0, timeoutMs = DEFAULT_WAIT_MS, label = '' } = {}) {
  const found = conn.messages.slice(from).find(predicate);
  if (found) return Promise.resolve(found);
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      off();
      const seen = conn.messages.slice(from).map((m) => m?.type ?? String(m).slice(0, 40));
      reject(new Error(`等不到 ${label || predicate.toString()}（${timeoutMs}ms）；收到：${seen.join(', ')}`));
    }, timeoutMs);
    const off = conn.onMessage((message) => {
      if (!predicate(message)) return;
      clearTimeout(timer);
      off();
      resolve(message);
    });
  });
}

export function waitForType(conn, type, options = {}) {
  return waitFor(conn, (message) => message?.type === type, { label: type, ...options });
}

/**
 * 柵欄：送 requestDiagnostics，等它的回覆。server 依序處理同一條連線的訊息，
 * 所以回覆一到，代表之前送的訊息「同步送出」的回應都已經收到（工坊的 MCP 也靠這個保證）。
 * 只有有權限的連線能用（唯讀連線送的會被拒絕、不會回）。
 */
export async function barrier(conn) {
  conn.send({ type: 'requestDiagnostics' });
  const nth = conn.diagnosticsRequested;
  const replies = () => conn.messages.filter((m) => m?.type === 'agentDiagnostics');
  if (replies().length < nth) {
    await waitFor(conn, () => replies().length >= nth, { from: conn.messages.length, label: `第 ${nth} 則 agentDiagnostics` });
  }
  barrierReplies.get(conn)?.add(replies()[nth - 1]);
}

/**
 * 唯讀連線的柵欄：唯讀連線送 requestDiagnostics 不會有回覆，改送一則「一定會被拒絕、而且拒絕時原樣帶回 saveId」的
 * saveCharacterProfiles。同一條連線的訊息依序處理，所以回覆一到，之前送的訊息該回的都已經收到。
 * 光靠靜默時間不夠：機器忙的時候，上一則的回覆晚到就會被算進下一步。
 */
export async function readOnlyBarrier(conn) {
  const saveId = `conformance-barrier-${crypto.randomUUID()}`;
  const from = conn.messages.length;
  conn.send({ type: 'saveCharacterProfiles', profiles: [], saveId });
  const reply = await waitFor(conn, (m) => m?.type === 'characterProfilesLoaded' && m.saveId === saveId, { from, label: '唯讀柵欄的回覆' });
  barrierReplies.get(conn)?.add(reply);
}

/** 等到連續 quietMs 都沒有新訊息 */
export async function quiet(conn, { quietMs = QUIET_MS, maxMs = 20_000 } = {}) {
  const start = Date.now();
  let last = conn.messages.length;
  let lastChange = Date.now();
  while (Date.now() - start < maxMs) {
    await new Promise((resolve) => setTimeout(resolve, 50));
    if (conn.messages.length !== last) {
      last = conn.messages.length;
      lastChange = Date.now();
    } else if (Date.now() - lastChange >= quietMs) {
      return;
    }
  }
}

/** 送 webviewReady 並收齊開場訊息：同步的一串，加上非同步才到的 hooksStatus（每個 provider 一則） */
export async function handshake(conn, { privileged = true } = {}) {
  const from = mark(conn);
  conn.send({ type: 'webviewReady' });
  await waitForType(conn, 'hooksStatus', { from });
  await (privileged ? barrier(conn) : readOnlyBarrier(conn));
  await quiet(conn);
  return since(conn, from);
}

/**
 * 一步：在 sender 送一則（或幾則）訊息，記下 sender 自己收到的與 observer（另一個分頁）收到的。
 * expect：sender 或 observer 一定要等到的訊息型別（非同步回應用）。
 */
export async function step({ sender, observer, send, expectSender = [], expectObserver = [], settle = false }) {
  const senderFrom = mark(sender);
  const observerFrom = observer ? mark(observer) : 0;
  for (const message of [].concat(send)) sender.send(message);
  for (const type of expectSender) await waitForType(sender, type, { from: senderFrom });
  for (const type of expectObserver) await waitForType(observer, type, { from: observerFrom });
  await barrier(sender);
  if (observer) await barrier(observer);
  if (settle) await quiet(sender);
  return {
    send,
    sender: since(sender, senderFrom),
    ...(observer ? { observer: since(observer, observerFrom) } : {}),
  };
}

/** 只留型別：大量訊息時先看順序 */
export function types(messages) {
  return messages.map((message) => message?.type ?? typeof message);
}

/** 從 from 起，type 型別的訊息累積到 count 則 */
function waitForCount(conn, type, count, { from, timeoutMs }) {
  let seen = conn.messages.slice(from).filter((m) => m?.type === type).length;
  if (seen >= count) return Promise.resolve();
  return waitFor(conn, (m) => m?.type === type && ++seen >= count, { from: conn.messages.length, timeoutMs, label: `${count} 則 ${type}` });
}

/**
 * 做一個外部動作（寫對話紀錄、POST hook），等指定的訊息出現，再等靜默，回傳這段期間 conn 收到的訊息。
 * until 的每一項是型別字串、[型別, 至少幾則]，或判斷單則訊息的函式。
 */
export async function act({ conn, action, until = [], quietMs = QUIET_MS, timeoutMs = DEFAULT_WAIT_MS }) {
  const from = mark(conn);
  await action();
  for (const entry of until) {
    if (typeof entry === 'function') {
      await waitFor(conn, entry, { from, timeoutMs });
      continue;
    }
    const [type, count] = Array.isArray(entry) ? entry : [entry, 1];
    await waitForCount(conn, type, count, { from, timeoutMs });
  }
  await quiet(conn, { quietMs });
  return since(conn, from);
}
