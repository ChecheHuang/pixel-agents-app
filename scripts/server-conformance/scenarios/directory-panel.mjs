// 工坊的資料夾面板（Node 版沒有的功能）：自動偵測 git repo 的上層資料夾、資料夾標籤、
// 移除偵測到的 repo、在已經不在的資料夾開 agent，以及沒帶 token 的唯讀連線看得到、做得了什麼。
import fs from 'node:fs';
import path from 'node:path';

import { snapshotFile } from '../lib/files.mjs';
import { barrier, handshake, mark, openOffice, quiet, readOnlyBarrier, since, waitFor, waitForType } from '../lib/office.mjs';
import { sleep } from '../lib/server.mjs';
import { attachTerminal, waitForText } from '../lib/terminal.mjs';

const SCAN_TIMEOUT_MS = 15_000;
const SCAN_POLL_MS = 50;
/** 假 claude（cmd）的提示字元：看到它才代表終端機真的在那個資料夾開起來了 */
const PROMPT = /proj>/;
/** 超過上限的標籤會被丟掉（crates/server 的 MAX_DIRECTORY_TAGS），多給幾個看它留幾個 */
const TOO_MANY_TAGS = Array.from({ length: 40 }, (_, index) => `t${index + 1}`);
/** 開場訊息裡跟資料夾面板有關的 */
const PANEL_TYPES = new Set(['directoriesLoaded', 'existingAgents', 'projectRootsLoaded']);

function makeRepository(dir) {
  fs.mkdirSync(path.join(dir, '.git'), { recursive: true });
}

/** 掃描結果的快取檔：每掃一次就重寫一次（內容沒變也寫），所以修改時間變了就是掃完了 */
function scanStamp(file) {
  return fs.existsSync(file) ? fs.statSync(file).mtimeMs : null;
}

async function waitForScan({ file, before }) {
  const deadline = Date.now() + SCAN_TIMEOUT_MS;
  while (scanStamp(file) === before) {
    if (Date.now() > deadline) throw new Error(`等不到專案掃描完成（${SCAN_TIMEOUT_MS}ms）：${file}`);
    await sleep(SCAN_POLL_MS);
  }
}

function panelView(burst) {
  return burst.filter((message) => PANEL_TYPES.has(message?.type));
}

export default {
  name: 'directory-panel',
  description:
    '資料夾面板：addProjectRoot／removeProjectRoot／rescanProjects（掃出哪些 repo、被拒絕的路徑、重複加、沒變不廣播）、saveDirectory 帶與不帶 tags、移除偵測到的 repo 後重掃不會跑回來、自己加回來就不再藏、在不存在的資料夾 launchAgent 被拒絕（directoryRejected）、開 agent 後的 lastUsed 與 directoryPath；唯讀連線收到的清單不含偵測到的與 lastUsed、agentCreated／existingAgents 不含路徑、收不到 projectRootsLoaded、送這些訊息一律被擋下；~/.pixel-agents 留下的檔案與重開後的狀態',
  async run(ctx) {
    const dirs = ctx.home();
    const code = path.join(dirs.home, 'code');
    const repo = (...parts) => path.join(code, ...parts);
    // 會被找到的：第一層兩個、第二層一個、剛好在最深那一層（上層資料夾往下 4 層）的一個
    makeRepository(repo('alpha'));
    makeRepository(repo('beta'));
    makeRepository(repo('group', 'gamma'));
    makeRepository(repo('nest', 'l2', 'l3', 'depth4'));
    // 不會被找到的：太深、在略過的資料夾裡、點開頭的資料夾裡、.git 是檔案（worktree／submodule）、不是 repo
    makeRepository(repo('nest', 'l2', 'l3', 'l4', 'depth5'));
    makeRepository(repo('node_modules', 'dep'));
    makeRepository(repo('.cache', 'tool'));
    fs.mkdirSync(repo('linked'), { recursive: true });
    fs.writeFileSync(path.join(repo('linked'), '.git'), 'gitdir: ../alpha/.git/worktrees/linked\n');
    fs.mkdirSync(repo('plain'), { recursive: true });
    // repo 裡面的 repo：找到外層就不再往裡找
    makeRepository(repo('alpha', 'vendored'));
    const notAFolder = path.join(dirs.home, 'notes.txt');
    fs.writeFileSync(notAFolder, 'not a folder');
    const gone = path.join(dirs.home, 'gone');

    const pixelAgentsDir = path.join(dirs.home, '.pixel-agents');
    const detectedFile = path.join(pixelAgentsDir, 'detected-projects.json');
    const panelFiles = () => ({
      'config.json': snapshotFile(path.join(pixelAgentsDir, 'config.json')),
      'detected-projects.json': snapshotFile(detectedFile),
      'directory-usage.json': snapshotFile(path.join(pixelAgentsDir, 'directory-usage.json')),
    });

    let server = await ctx.start(dirs);
    const sender = await openOffice({ server });
    const observer = await openOffice({ server });
    const readOnly = await openOffice({ server, withToken: false });
    const initial = {
      privileged: panelView(await handshake(sender)),
      readOnly: panelView(await handshake(readOnly, { privileged: false })),
    };
    await handshake(observer);

    /**
     * 一步：sender 送出，記下 sender、另一個有權限的分頁、唯讀分頁各收到什麼。
     * scans：這一步會觸發背景掃描，等它掃完（掃完才廣播，沒變就不廣播）再收。
     */
    const steps = [];
    const run = async (label, { send, expectSender = [], expectReadOnly = [], scans = false }) => {
      const from = { sender: mark(sender), observer: mark(observer), readOnly: mark(readOnly) };
      const before = scanStamp(detectedFile);
      sender.send(send);
      for (const type of expectSender) await waitForType(sender, type, { from: from.sender });
      for (const type of expectReadOnly) await waitForType(readOnly, type, { from: from.readOnly });
      if (scans) await waitForScan({ file: detectedFile, before });
      await barrier(sender);
      await barrier(observer);
      // 掃描的廣播在寫完快取檔之後才送（沒變就不送）：這種只能等安靜。廣播是同時寫給每條連線的，看 sender 就夠
      if (scans) await quiet(sender);
      await readOnlyBarrier(readOnly);
      steps.push({
        label,
        send,
        sender: since(sender, from.sender),
        observer: since(observer, from.observer),
        readOnly: since(readOnly, from.readOnly),
      });
    };

    // ── 上層資料夾 ──
    await run('addProjectRoot 不存在的資料夾（拒絕，只回發訊者）', {
      send: { type: 'addProjectRoot', path: gone },
      expectSender: ['projectRootsLoaded'],
    });
    await run('addProjectRoot 空字串（拒絕）', { send: { type: 'addProjectRoot', path: '  ' }, expectSender: ['projectRootsLoaded'] });
    await run('addProjectRoot 是檔案（拒絕）', { send: { type: 'addProjectRoot', path: notAFolder }, expectSender: ['projectRootsLoaded'] });
    await run('addProjectRoot（掃出底下的 repo）', {
      send: { type: 'addProjectRoot', path: code },
      expectSender: ['projectRootsLoaded', 'directoriesLoaded'],
      expectReadOnly: ['directoriesLoaded'],
      scans: true,
    });
    await run('addProjectRoot 同一個資料夾（換一種寫法：斜線、結尾多一個分隔符號。不重複加，重掃沒變不廣播清單）', {
      send: { type: 'addProjectRoot', path: `${code.split(path.sep).join('/')}/` },
      expectSender: ['projectRootsLoaded'],
      scans: true,
    });
    await run('rescanProjects（沒有變：不廣播）', { send: { type: 'rescanProjects' }, scans: true });

    // ── 標籤 ──
    await run('saveDirectory 帶 tags（前後空白、空的、重複的會整理掉）', {
      send: { type: 'saveDirectory', name: 'Proj', path: dirs.work, tags: [' work ', 'work', '', 'client-a', 7] },
      expectSender: ['directorySaved'],
    });
    await run('saveDirectory 不帶 tags（改名：沿用原本的標籤）', {
      send: { type: 'saveDirectory', name: 'Proj renamed', path: dirs.work, previousPath: dirs.work },
      expectSender: ['directorySaved'],
    });
    await run('saveDirectory 不帶 tags 也不帶 previousPath（同一個路徑再存一次：沿用）', {
      send: { type: 'saveDirectory', name: 'Proj', path: dirs.work },
      expectSender: ['directorySaved'],
    });
    await run('saveDirectory 帶太多 tags（只留上限以內的）', {
      send: { type: 'saveDirectory', name: 'Proj', path: dirs.work, previousPath: dirs.work, tags: TOO_MANY_TAGS },
      expectSender: ['directorySaved'],
    });
    await run('saveDirectory tags 是空陣列（清掉標籤）', {
      send: { type: 'saveDirectory', name: 'Proj', path: dirs.work, previousPath: dirs.work, tags: [] },
      expectSender: ['directorySaved'],
    });
    await run('saveDirectory 偵測到的 repo 加標籤（變成使用者的資料夾）', {
      send: { type: 'saveDirectory', name: 'Alpha', path: repo('alpha'), tags: ['oss'] },
      expectSender: ['directorySaved'],
    });

    // ── 移除偵測到的 repo ──
    await run('removeDirectory 偵測到的 repo（從清單藏起來）', {
      send: { type: 'removeDirectory', path: repo('beta') },
      expectSender: ['directoriesLoaded'],
    });
    const filesAfterHide = panelFiles();
    await run('rescanProjects（藏起來的不會跑回來；沒有變不廣播）', { send: { type: 'rescanProjects' }, scans: true });
    makeRepository(repo('delta'));
    await run('多了一個 repo 之後 rescanProjects（新的出現，藏起來的還是不在）', {
      send: { type: 'rescanProjects' },
      expectSender: ['directoriesLoaded'],
      scans: true,
    });
    await run('saveDirectory 藏起來的 repo（自己加回來：不再藏）', {
      send: { type: 'saveDirectory', name: 'beta', path: repo('beta') },
      expectSender: ['directorySaved'],
    });
    await run('removeDirectory 加了標籤的偵測 repo（使用者那一筆拿掉，也藏起來）', {
      send: { type: 'removeDirectory', path: repo('alpha') },
      expectSender: ['directoriesLoaded'],
    });

    // ── 開 agent ──
    await run('launchAgent 在不存在的資料夾（拒絕：directoryRejected，不開 agent）', {
      send: { type: 'launchAgent', directoryPath: gone },
      expectSender: ['directoryRejected'],
    });
    await run('launchAgent 在使用者的資料夾（agentCreated 帶 directoryPath、清單多了 lastUsed）', {
      send: { type: 'launchAgent', directoryPath: dirs.work },
      expectSender: ['terminalSessionOpened', 'directoriesLoaded'],
      expectReadOnly: ['agentCreated', 'directoriesLoaded'],
    });
    const agentId = sender.messages.find((message) => message?.type === 'terminalSessionOpened')?.agentId;
    const terminal = await attachTerminal({ server, agentId });
    await waitForText(terminal, PROMPT);
    terminal.close();

    // 這時才連上的分頁：有權限的拿到 agent 的路徑與完整清單，唯讀的沒有
    const lateTabs = {};
    for (const [label, privileged] of [['privileged', true], ['readOnly', false]]) {
      const tab = await openOffice({ server, withToken: privileged });
      lateTabs[label] = panelView(await handshake(tab, { privileged }));
      tab.close();
    }

    // ── 唯讀連線送這些訊息：一律沒有回覆、別的分頁沒看到、檔案沒變、也沒有觸發掃描 ──
    const filesBeforeRefusals = JSON.stringify(panelFiles());
    const stampBeforeRefusals = scanStamp(detectedFile);
    const readOnlyRefusals = [];
    for (const message of [
      { type: 'addProjectRoot', path: dirs.work },
      { type: 'removeProjectRoot', path: code },
      { type: 'rescanProjects' },
      { type: 'saveDirectory', name: 'Proj', path: dirs.work, previousPath: dirs.work, tags: ['from-viewer'] },
      { type: 'removeDirectory', path: repo('delta') },
      { type: 'launchAgent', directoryPath: gone },
      { type: 'launchAgent', directoryPath: dirs.work },
    ]) {
      const from = mark(readOnly);
      const observerFrom = mark(observer);
      readOnly.send(message);
      await readOnlyBarrier(readOnly);
      await barrier(observer);
      readOnlyRefusals.push({ send: message, reply: since(readOnly, from), observerSaw: since(observer, observerFrom) });
    }
    // 真的觸發了掃描的話是背景做的：多等一下再看快取檔
    await quiet(observer);
    const refusalsLeftNoTrace = {
      filesUnchanged: JSON.stringify(panelFiles()) === filesBeforeRefusals,
      noScanTriggered: scanStamp(detectedFile) === stampBeforeRefusals,
    };

    // ── 關掉 agent，再拿掉、加回上層資料夾 ──
    {
      const from = mark(observer);
      sender.send({ type: 'closeAgent', id: agentId });
      await waitFor(observer, (m) => m?.type === 'agentClosed' && m.id === agentId, { from });
      await waitFor(observer, (m) => m?.type === 'terminalSessionClosed' && m.agentId === agentId, { from });
      await barrier(sender);
    }
    await run('removeProjectRoot（偵測到的全部從清單消失）', {
      send: { type: 'removeProjectRoot', path: code },
      expectSender: ['projectRootsLoaded', 'directoriesLoaded'],
      expectReadOnly: ['directoriesLoaded'],
      scans: true,
    });
    await run('removeProjectRoot 不在清單裡的（清單不變，照樣回覆）', {
      send: { type: 'removeProjectRoot', path: gone },
      expectSender: ['projectRootsLoaded'],
      scans: true,
    });
    await run('addProjectRoot 加回來（之前藏起來的還是藏著）', {
      send: { type: 'addProjectRoot', path: code },
      expectSender: ['projectRootsLoaded', 'directoriesLoaded'],
      expectReadOnly: ['directoriesLoaded'],
      scans: true,
    });

    const filesAtEnd = panelFiles();
    for (const conn of [sender, observer, readOnly]) conn.close();

    // ── 重開 server：上層資料夾、偵測結果、標籤、最近使用都還在；快取還新，不重掃 ──
    await server.stop();
    const stampBeforeRestart = scanStamp(detectedFile);
    server = await ctx.start(dirs);
    const afterRestart = {};
    for (const [label, privileged] of [['privileged', true], ['readOnly', false]]) {
      const tab = await openOffice({ server, withToken: privileged });
      afterRestart[label] = panelView(await handshake(tab, { privileged }));
      tab.close();
    }
    afterRestart.noRescanWhileCacheIsFresh = scanStamp(detectedFile) === stampBeforeRestart;

    return { initial, steps, filesAfterHide, lateTabs, readOnlyRefusals, refusalsLeftNoTrace, filesAtEnd, afterRestart };
  },
};
