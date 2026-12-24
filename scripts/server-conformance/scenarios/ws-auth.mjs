// /ws 握手的權限規則，以及唯讀連線送出修改時 server 怎麼回。
import path from 'node:path';

import { snapshotTree } from '../lib/files.mjs';
import { barrier, handshake, mark, openOffice, readOnlyBarrier, since, waitForType } from '../lib/office.mjs';
import { connectWs } from '../lib/ws.mjs';

const VERDICT_TIMEOUT_MS = 5_000;

/** 連一次、送 webviewReady，看是被關掉（代碼、原因）還是連上（唯讀與否、終端機能不能用） */
async function probe({ server, path: wsPath, host, origin }) {
  const conn = await connectWs({ port: server.port, path: wsPath, host, origin });
  if (!conn.accepted) return { upgraded: false, httpStatus: conn.httpStatus };
  conn.send({ type: 'webviewReady' });
  const verdict = await Promise.race([
    conn.closed.then((info) => ({ closed: { code: info.code, reason: info.reason } })),
    waitForType(conn, 'terminalAvailability', { timeoutMs: VERDICT_TIMEOUT_MS }).then(() => {
      const access = conn.messages.find((m) => m?.type === 'officeAccess');
      const terminal = conn.messages.find((m) => m?.type === 'terminalAvailability');
      return { readOnly: access?.readOnly, terminalAvailable: terminal?.available, terminalReason: terminal?.reason };
    }),
  ]);
  conn.close();
  return { upgraded: true, ...verdict };
}

/** 唯讀連線會送的每一種修改，與預期的「打回票」回覆（沒有回覆的就等靜默） */
const READ_ONLY_ATTEMPTS = [
  { type: 'setSoundEnabled', enabled: false },
  { type: 'setAlwaysShowLabels', enabled: true },
  { type: 'setGhostHeadlessAgents', enabled: true },
  { type: 'setWatchAllSessions', enabled: true },
  { type: 'setShowAreas', enabled: true },
  { type: 'setBypassPermissions', enabled: true },
  { type: 'setShowHostDirectories', enabled: true },
  { type: 'setHooksEnabled', providerId: 'claude', enabled: true },
  { type: 'addExternalAssetDirectory', path: 'C:\\nowhere' },
  { type: 'removeExternalAssetDirectory', path: 'C:\\nowhere' },
  { type: 'saveCardOrder', order: [1] },
  { type: 'saveAreaMappings', mappings: { proj: ['a'] } },
  { type: 'saveCharacterProfiles', profiles: [{ body: 'body_1' }], saveId: 'ro-save-1' },
  { type: 'saveLayout', layout: { version: 1, cols: 1, rows: 1, tiles: [0], furniture: [] } },
  { type: 'saveAgentSeats', seats: { 1: { palette: 0, repeat: 0, seatId: null } } },
  { type: 'saveDirectory', name: 'x', path: 'C:\\nowhere' },
  { type: 'removeDirectory', path: 'C:\\nowhere' },
  { type: 'setLastSeenVersion', version: '9.9.9' },
  { type: 'setHooksInfoShown' },
  { type: 'hooksConsentResponse', providerId: 'claude', choice: 'install' },
  { type: 'setUsageBridgeEnabled', providerId: 'claude', enabled: true },
  { type: 'launchAgent', directoryPath: 'C:\\nowhere' },
  { type: 'closeAgent', id: 1 },
  { type: 'requestDiagnostics' },
  { type: 'requestConversations' },
  { type: 'requestDirectorySuggestions' },
];

export default {
  name: 'ws-auth',
  description:
    '/ws 握手：token 在 query、Origin 必須同源（跟 Host 比）、只有 loopback Host 帶對 token 才有權限；唯讀連線送出各種修改時的回覆（或沉默）與磁碟不變；壞掉的 JSON 不會斷線',
  async run(ctx) {
    const dirs = ctx.home();
    const server = await ctx.start(dirs);
    const { port, token } = server;
    const tokenQuery = `?token=${encodeURIComponent(token)}`;
    const local = `127.0.0.1:${port}`;

    const cases = {
      '沒 token、沒 Origin': { path: '/ws' },
      '正確 token、沒 Origin': { path: `/ws${tokenQuery}` },
      '錯的 token': { path: '/ws?token=wrong' },
      '空的 token': { path: '/ws?token=' },
      'token 放在別的參數名': { path: `/ws?auth=${token}` },
      '正確 token、Origin 與 Host 同源': { path: `/ws${tokenQuery}`, origin: `http://${local}` },
      '正確 token、Origin 不同源（evil.com）': { path: `/ws${tokenQuery}`, origin: 'http://evil.com' },
      '正確 token、Origin 是 localhost 但 Host 是 127.0.0.1': { path: `/ws${tokenQuery}`, origin: `http://localhost:${port}` },
      '正確 token、Host 與 Origin 都是 localhost': { path: `/ws${tokenQuery}`, host: `localhost:${port}`, origin: `http://localhost:${port}` },
      '正確 token、Host 是 [::1]': { path: `/ws${tokenQuery}`, host: `[::1]:${port}` },
      '正確 token、Host 是 evil.com（DNS rebinding）': { path: `/ws${tokenQuery}`, host: `evil.com:${port}` },
      '正確 token、Host 與 Origin 都是 evil.com': { path: `/ws${tokenQuery}`, host: `evil.com:${port}`, origin: `http://evil.com:${port}` },
      '正確 token、Host 是區網 IP': { path: `/ws${tokenQuery}`, host: `192.168.1.10:${port}` },
      '沒 token、Origin 是 null': { path: '/ws', origin: 'null' },
      '不是 /ws 的路徑（/wsx）': { path: '/wsx' },
    };
    const handshakes = {};
    for (const [label, options] of Object.entries(cases)) {
      handshakes[label] = await probe({ server, ...options });
    }

    // ── 唯讀連線送修改 ──
    const pixelAgentsDir = path.join(dirs.home, '.pixel-agents');
    const observer = await openOffice({ server });
    await handshake(observer);
    const readOnly = await openOffice({ server, withToken: false });
    await handshake(readOnly, { privileged: false });
    const filesBefore = JSON.stringify(snapshotTree(pixelAgentsDir));
    const refusals = [];
    for (const message of READ_ONLY_ATTEMPTS) {
      const from = mark(readOnly);
      const observerFrom = mark(observer);
      readOnly.send(message);
      await readOnlyBarrier(readOnly);
      await barrier(observer);
      refusals.push({ send: message, reply: since(readOnly, from), observerSaw: since(observer, observerFrom) });
    }
    const filesUnchanged = JSON.stringify(snapshotTree(pixelAgentsDir)) === filesBefore;
    readOnly.close();

    // ── 壞掉的訊息：不斷線、後面的訊息照常處理 ──
    const from = mark(observer);
    observer.send('{not json');
    observer.send({ noType: true });
    observer.send({ type: 'definitelyNotAMessageType' });
    observer.send({ type: 'focusAgent', id: 999 });
    observer.send({ type: 'exportLayout' });
    observer.send({ type: 'importLayout' });
    observer.send({ type: 'openSessionsFolder' });
    observer.send({ type: 'exportFile', filename: 'x.json', dataBase64: 'e30=' });
    await barrier(observer);
    const malformed = { repliesBeforeDiagnostics: since(observer, from), stillOpen: observer.closeInfo === null };
    observer.close();

    return { handshakes, readOnlyRefusals: refusals, readOnlyFilesUnchanged: filesUnchanged, malformedAndNoOpMessages: malformed };
  },
};
