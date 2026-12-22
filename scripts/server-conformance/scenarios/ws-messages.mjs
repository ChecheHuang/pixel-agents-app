// 工坊與頁面實際會送的 client→server 訊息（agent、hook、終端機相關的另有情境）：
// 每一則送出後，送的那個分頁收到什麼、另一個分頁收到什麼（廣播），磁碟上留下什麼；
// 最後新連線與重開 server 後設定是否還在。
import fs from 'node:fs';
import path from 'node:path';

import { appendRecords, records, transcriptPathFor } from '../lib/claude.mjs';
import { snapshotTree } from '../lib/files.mjs';
import { handshake, openOffice, quiet, step } from '../lib/office.mjs';

/** 存角色設定後 server 會監看 characters.json（每 2 秒輪詢一次）；要等夠久才知道會不會多送一次 */
const PROFILE_WATCH_QUIET_MS = 3_000;
const SUGGESTION_SESSION_ID = '22222222-2222-4222-8222-222222222222';

/** 重新連線／重開後，跟設定有關的開場訊息 */
function persistedView(burst) {
  const wanted = new Set(['settingsLoaded', 'areaMappingsLoaded', 'directoriesLoaded', 'cardOrderLoaded', 'layoutLoaded', 'characterProfilesLoaded', 'recentCharactersLoaded']);
  return burst.filter((message) => wanted.has(message?.type));
}

export default {
  name: 'ws-messages',
  description:
    '有權限的分頁逐一送出設定類訊息（音效、標籤、Areas、略過權限、資料夾 CRUD 與建議、卡片順序、版面、角色設定、座位、外部素材資料夾、對話清單與搜尋、診斷），記錄送出者與另一分頁收到的訊息、~/.pixel-agents 的檔案；之後新連線與重開 server 時讀回的設定',
  async run(ctx) {
    const dirs = ctx.home();
    ctx.normalizer.keep(SUGGESTION_SESSION_ID);
    // 資料夾建議來源：另一個專案的對話紀錄（記錄裡的 cwd 是存在的資料夾）
    const otherProject = path.join(dirs.home, 'work', 'other');
    fs.mkdirSync(otherProject, { recursive: true });
    const suggestionRecords = records({ sessionId: SUGGESTION_SESSION_ID, cwd: otherProject });
    appendRecords(transcriptPathFor({ home: dirs.home, cwd: otherProject, sessionId: SUGGESTION_SESSION_ID }), [
      suggestionRecords.userPrompt('hello from another project'),
      suggestionRecords.lastPrompt('hello from another project'),
    ]);
    const assetDir = path.join(dirs.home, 'my-assets');
    fs.mkdirSync(assetDir, { recursive: true });

    let server = await ctx.start(dirs);
    const sender = await openOffice({ server });
    const observer = await openOffice({ server });
    const initialBurst = await handshake(sender);
    await handshake(observer);
    const defaultProfiles = initialBurst.find((m) => m.type === 'characterProfilesLoaded')?.profiles ?? [];
    const defaultLayout = initialBurst.find((m) => m.type === 'layoutLoaded')?.layout ?? null;

    const steps = [];
    const run = async (label, options) => {
      steps.push({ label, ...(await step({ sender, observer, ...options })) });
    };

    await run('setSoundEnabled false', { send: { type: 'setSoundEnabled', enabled: false } });
    await run('setLastSeenVersion', { send: { type: 'setLastSeenVersion', version: '1.2.3' } });
    await run('setAlwaysShowLabels true', { send: { type: 'setAlwaysShowLabels', enabled: true } });
    await run('setGhostHeadlessAgents true', { send: { type: 'setGhostHeadlessAgents', enabled: true } });
    await run('setHooksInfoShown', { send: { type: 'setHooksInfoShown' } });
    await run('setWatchAllSessions true', { send: { type: 'setWatchAllSessions', enabled: true } });
    await run('setWatchAllSessions false', { send: { type: 'setWatchAllSessions', enabled: false } });
    await run('setShowAreas true', { send: { type: 'setShowAreas', enabled: true } });
    await run('setBypassPermissions true', { send: { type: 'setBypassPermissions', enabled: true } });
    await run('setBypassPermissions 不是布林（忽略）', { send: { type: 'setBypassPermissions', enabled: 'yes' } });
    await run('setShowHostDirectories true', { send: { type: 'setShowHostDirectories', enabled: true } });
    await run('setShowHostDirectories false', { send: { type: 'setShowHostDirectories', enabled: false } });

    await run('saveDirectory 新增', { send: { type: 'saveDirectory', name: 'Proj', path: dirs.work } });
    await run('saveDirectory 路徑不存在（拒絕）', {
      send: { type: 'saveDirectory', name: 'Ghost', path: path.join(dirs.home, 'does-not-exist') },
    });
    await run('saveDirectory 空路徑（拒絕）', { send: { type: 'saveDirectory', name: 'Empty', path: '' } });
    await run('saveDirectory 改名＋預設角色（工坊 agent-info.js 的寫法）', {
      send: { type: 'saveDirectory', name: 'Project X', path: dirs.work, previousPath: dirs.work, characters: [2, 0], characterOrder: 'priority' },
    });
    await run('saveDirectory 第二個（工坊 file-drop.js 的寫法：只有 name、path）', {
      send: { type: 'saveDirectory', name: 'other', path: otherProject },
    });
    await run('requestDirectorySuggestions', { send: { type: 'requestDirectorySuggestions' } });
    await run('removeDirectory 第二個', { send: { type: 'removeDirectory', path: otherProject } });
    await run('removeDirectory 不存在的', { send: { type: 'removeDirectory', path: path.join(dirs.home, 'nope') } });
    await run('requestDirectorySuggestions（刪掉後又出現在建議裡）', { send: { type: 'requestDirectorySuggestions' } });

    await run('saveAreaMappings', { send: { type: 'saveAreaMappings', mappings: { 'Project X': ['area-1'] } } });
    await run('saveCardOrder（沒有 agent，會被清空）', { send: { type: 'saveCardOrder', order: [3, 1, 2] } });
    await run('saveAgentSeats（不存在的 agent）', {
      send: { type: 'saveAgentSeats', seats: { 7: { palette: 1, repeat: 0, seatId: 'seat-a' } } },
    });
    if (defaultLayout) {
      const edited = { ...defaultLayout, conformanceEdit: true };
      await run('saveLayout', { send: { type: 'saveLayout', layout: edited }, settle: true });
    }
    const renamed = defaultProfiles.map((profile, index) => (index === 0 ? { ...profile, name: 'Renamed First' } : profile));
    steps.push({
      label: 'saveCharacterProfiles（改第一個角色的名字）',
      ...(await step({ sender, observer, send: { type: 'saveCharacterProfiles', profiles: renamed, saveId: 'save-1', items: [] } })),
    });
    await quiet(observer, { quietMs: PROFILE_WATCH_QUIET_MS });
    steps.push({
      label: 'saveCharacterProfiles 內容不合格式（拒絕）',
      ...(await step({ sender, observer, send: { type: 'saveCharacterProfiles', profiles: 'nope', saveId: 'save-2' } })),
    });
    await run('addExternalAssetDirectory（空資料夾）', {
      send: { type: 'addExternalAssetDirectory', path: assetDir },
      expectSender: ['furnitureAssetsLoaded'],
      settle: true,
    });
    await run('addExternalAssetDirectory 同一個（不重複加）', {
      send: { type: 'addExternalAssetDirectory', path: assetDir },
      expectSender: ['furnitureAssetsLoaded'],
      settle: true,
    });
    await run('removeExternalAssetDirectory', {
      send: { type: 'removeExternalAssetDirectory', path: assetDir },
      expectSender: ['furnitureAssetsLoaded'],
      settle: true,
    });
    await run('requestConversations（MCP 的寫法：不帶 limits）', { send: { type: 'requestConversations' } });
    await run('requestConversations 帶 limits', {
      send: { type: 'requestConversations', limits: [{ directoryPath: dirs.work, count: 10 }] },
    });
    await run('searchConversations', { send: { type: 'searchConversations', query: 'hello', limit: 5 } });
    await run('searchConversations 空字串（忽略）', { send: { type: 'searchConversations', query: '', limit: 5 } });
    await run('requestDiagnostics（沒有 agent）', { send: { type: 'requestDiagnostics' } });
    await run('focusAgent／closeAgent 不存在的 agent', { send: [{ type: 'focusAgent', id: 42 }, { type: 'closeAgent', id: 42 }] });

    const pixelAgentsDir = path.join(dirs.home, '.pixel-agents');
    const filesAfterSteps = snapshotTree(pixelAgentsDir);
    sender.close();
    observer.close();

    // 新分頁：讀回的設定
    const reconnect = await openOffice({ server });
    const reconnectView = persistedView(await handshake(reconnect));
    reconnect.close();

    // 重開 server（同一個家目錄）
    await server.stop();
    server = await ctx.start(dirs);
    const afterRestart = await openOffice({ server });
    const restartView = persistedView(await handshake(afterRestart));
    afterRestart.close();

    return {
      steps,
      filesAfterSteps,
      reconnectView,
      restartViewSameAsReconnect: JSON.stringify(restartView) === JSON.stringify(reconnectView),
      restartView: JSON.stringify(restartView) === JSON.stringify(reconnectView) ? '（同 reconnectView）' : restartView,
    };
  },
};
