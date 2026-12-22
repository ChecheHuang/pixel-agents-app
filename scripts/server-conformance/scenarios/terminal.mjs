// 從辦公室開 agent（launchAgent／resumeConversation）與 /terminal/<id>：
// 假的 claude 其實是普通的 shell（Windows 上是 cmd.exe 的複本，放在 PATH 最前面），
// 所以能驗證 server 怎麼啟動它（參數、環境變數、工作資料夾）、終端機輸入輸出、改大小、斷線重連的畫面還原、結束碼。
import path from 'node:path';

import { appendRecords, records, transcriptPathFor } from '../lib/claude.mjs';
import { barrier, handshake, mark, openOffice, since, step, waitFor } from '../lib/office.mjs';
import { attachTerminal, frameShape, waitForFrame, waitForText } from '../lib/terminal.mjs';

const PAST_SESSION = 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa';
const PICKED_PALETTE = 3;
/** 探測用的寬度：啟動命令列很長，窄的終端機會折行 */
const PROBE_COLS = 400;
const PROBE_ROWS = 30;
/** 看畫面上的這一行，知道 server 怎麼啟動假的 claude */
const PROBE_COMMAND = 'echo PROBE[%CMDCMDLINE%][%PWD%][%TERM%][%COLORTERM%][%LANG%][%CD%]\r';
const PROBE_OUTPUT = /PROBE\[([^%\]]*)\]\[([^%\]]*)\]\[([^%\]]*)\]\[([^%\]]*)\]\[([^%\]]*)\]\[([^%\]]*)\]/;
/** cmd 的提示字元：工作資料夾後面接 > */
const PROMPT = /proj>|home>/;

/** 關閉碼與原因：被拒絕的 /terminal 連線 */
async function terminalVerdict(options) {
  const conn = await attachTerminal(options);
  if (!conn.accepted) return { upgraded: false, httpStatus: conn.httpStatus };
  const info = await conn.closed;
  return { upgraded: true, closeCode: info.code, closeReason: info.reason, framesBeforeClose: conn.messages.length };
}

/** 從畫面讀出探測行 */
async function probeLaunch(term) {
  const from = term.messages.length;
  term.resize(PROBE_COLS, PROBE_ROWS);
  term.input(PROBE_COMMAND);
  const { match } = await waitForText(term, PROBE_OUTPUT, { fromFrame: from });
  const [, commandLine, pwd, termName, colorTerm, lang, cd] = match;
  return { commandLine: commandLine.trim(), pwd, term: termName, colorTerm, lang, cd };
}

export default {
  name: 'terminal',
  description:
    'launchAgent（指定資料夾與角色、不指定資料夾、略過權限開著）、resumeConversation：server 啟動假 claude 的命令列／環境／工作資料夾、agentCreated 與 terminalSessionOpened 廣播；/terminal 的驗證（token、Origin、Host、不存在的 agent）；輸入輸出、改大小、斷線重連先收到畫面還原（replay）再接續即時輸出、兩個連線同時看；新分頁補送 terminalSessionOpened；shell 自己結束（exit 3）與 closeAgent 結束的訊息與結束碼；對話清單與搜尋',
  async run(ctx) {
    const dirs = ctx.home();
    ctx.normalizer.keep(PAST_SESSION);
    // 一個以前的對話：resumeConversation 與對話清單用
    const pastFile = transcriptPathFor({ home: dirs.home, cwd: dirs.work, sessionId: PAST_SESSION });
    const past = records({ sessionId: PAST_SESSION, cwd: dirs.work });
    appendRecords(pastFile, [past.userPrompt('Refactor the parser'), past.aiTitle('Parser refactor'), past.lastPrompt('Refactor the parser')]);

    const server = await ctx.start(dirs);
    const sender = await openOffice({ server });
    const observer = await openOffice({ server });
    await handshake(sender);
    await handshake(observer);
    const result = {};

    result.saveDirectory = await step({ sender, observer, send: { type: 'saveDirectory', name: 'Proj', path: dirs.work } });

    // ── 1. 開 agent：指定資料夾與角色 ──
    {
      const from = mark(sender);
      const recorded = await step({
        sender,
        observer,
        send: { type: 'launchAgent', directoryPath: dirs.work, palette: PICKED_PALETTE },
        expectSender: ['terminalSessionOpened'],
        expectObserver: ['terminalSessionOpened'],
      });
      const created = since(sender, from).find((m) => m.type === 'agentCreated');
      result.launch = { ...recorded, pickedPaletteHonored: created?.palette === PICKED_PALETTE };
    }
    const agentId = 1;

    // ── 2. /terminal 的驗證 ──
    result.terminalAuth = {
      '沒 token': await terminalVerdict({ server, agentId, withToken: false }),
      '錯的 token': await terminalVerdict({ server, agentId, token: 'wrong' }),
      'Origin 不同源': await terminalVerdict({ server, agentId, origin: 'http://evil.com' }),
      'Host 是 evil.com': await terminalVerdict({ server, agentId, host: `evil.com:${server.port}` }),
      '不存在的 agent（999）': await terminalVerdict({ server, agentId: 999 }),
      'agent id 不是數字': await terminalVerdict({ server, agentId: 'abc' }),
    };

    // ── 3. 連上、等提示字元、探測啟動方式 ──
    const term = await attachTerminal({ server, agentId });
    await waitForText(term, PROMPT);
    const firstFrame = term.messages[0];
    result.firstAttach = { firstFrameType: firstFrame?.type, cols: firstFrame?.cols, rows: firstFrame?.rows };
    result.launchProbe = await probeLaunch(term);

    // ── 4. 輸入與輸出 ──
    {
      const from = term.messages.length;
      term.input('set /a 1234+4321\r');
      await waitForText(term, /\n\s*5555/, { fromFrame: from });
      result.io = { outputContainsResult: true, framesAfterInput: frameShape({ messages: term.messages.slice(from) }) };
    }

    // ── 5. 改大小 → 斷線 → 重連：第一則是 replay（新的大小、含之前的輸出），之後接即時輸出 ──
    term.resize(100, 30);
    // 等 resize 生效：靠一次輸入輸出來回確認 server 已處理完前面的 frame
    {
      const from = term.messages.length;
      term.input('set /a 7+7\r');
      await waitForText(term, /\n\s*14/, { fromFrame: from });
    }
    term.close();
    await term.closed;
    const again = await attachTerminal({ server, agentId });
    const replay = await waitForFrame(again, 'replay');
    result.reattach = {
      firstFrameType: again.messages[0]?.type,
      cols: replay.cols,
      rows: replay.rows,
      replayContainsEarlierOutput: replay.data.includes('5555'),
    };
    {
      const from = again.messages.length;
      again.input('set /a 2000+22\r');
      await waitForText(again, /\n\s*2022/, { fromFrame: from });
      result.reattach.liveOutputContinues = true;
    }

    // ── 6. 兩條連線同時看：一邊輸入，兩邊都收到 ──
    const second = await attachTerminal({ server, agentId });
    await waitForFrame(second, 'replay');
    {
      const fromA = again.messages.length;
      const fromB = second.messages.length;
      again.input('set /a 1111*3\r');
      await waitForText(again, /\n\s*3333/, { fromFrame: fromA });
      await waitForText(second, /\n\s*3333/, { fromFrame: fromB });
      result.twoViewers = { bothSawOutput: true };
    }
    second.close();

    // 不合格式的 frame 被忽略、連線不斷
    again.send({ type: 'resize', cols: 0, rows: 10 });
    again.send({ type: 'resize', cols: 2000, rows: 10 });
    again.send({ type: 'nope' });
    again.send('not json');
    {
      const from = again.messages.length;
      again.input('set /a 40+2\r');
      await waitForText(again, /\n\s*42/, { fromFrame: from });
      result.malformedFramesIgnored = again.closeInfo === null;
    }

    // ── 7. 對話清單：以前的對話＋正在跑的 agent ──
    result.conversations = await step({ sender, send: { type: 'requestConversations' } });
    result.search = await step({ sender, send: { type: 'searchConversations', query: 'parser', limit: 10, directoryPath: dirs.work } });

    // ── 8. 新分頁：補送 terminalSessionOpened；唯讀分頁不補 ──
    {
      const tab = await openOffice({ server });
      const burst = await handshake(tab);
      result.newTabTerminalMessages = burst.filter((m) => ['existingAgents', 'terminalSessionOpened', 'terminalAvailability'].includes(m?.type));
      tab.close();
      const readOnly = await openOffice({ server, withToken: false });
      const roBurst = await handshake(readOnly, { privileged: false });
      result.readOnlyTabTerminalMessages = roBurst.filter((m) => ['existingAgents', 'terminalSessionOpened', 'terminalAvailability'].includes(m?.type));
      readOnly.close();
    }

    // ── 9. shell 自己結束：終端機收到 exit，辦公室收到 terminalSessionClosed 與 agentClosed ──
    {
      const from = mark(observer);
      again.input('exit 3\r');
      const exitFrame = await waitForFrame(again, 'exit');
      await waitFor(observer, (m) => m?.type === 'agentClosed' && m.id === agentId, { from });
      await waitFor(observer, (m) => m?.type === 'terminalSessionClosed' && m.agentId === agentId, { from });
      await barrier(observer);
      result.shellExit = {
        exitFrame,
        lastFrameIsExit: again.messages[again.messages.length - 1]?.type === 'exit',
        office: since(observer, from),
        reattachAfterExit: await terminalVerdict({ server, agentId }),
      };
      again.close();
    }

    // ── 10. 接續以前的對話 ──
    {
      const recorded = await step({
        sender,
        observer,
        send: { type: 'resumeConversation', sessionId: PAST_SESSION, directoryPath: dirs.work },
        expectSender: ['terminalSessionOpened'],
      });
      const resumedId = recorded.sender.find((m) => m.type === 'terminalSessionOpened')?.agentId;
      const resumedTerm = await attachTerminal({ server, agentId: resumedId });
      await waitForText(resumedTerm, PROMPT);
      result.resume = { ...recorded, probe: await probeLaunch(resumedTerm) };
      // closeAgent：server 結束這個終端機
      const from = mark(observer);
      sender.send({ type: 'closeAgent', id: resumedId });
      const exitFrame = await waitForFrame(resumedTerm, 'exit');
      await waitFor(observer, (m) => m?.type === 'agentClosed' && m.id === resumedId, { from });
      await waitFor(observer, (m) => m?.type === 'terminalSessionClosed' && m.agentId === resumedId, { from });
      await barrier(observer);
      result.closeAgent = { exitFrameSeen: exitFrame.type === 'exit', office: since(observer, from) };
      resumedTerm.close();
    }

    // ── 11. 不指定資料夾＋略過權限開著 ──
    result.bypass = await step({ sender, observer, send: { type: 'setBypassPermissions', enabled: true } });
    {
      const recorded = await step({ sender, observer, send: { type: 'launchAgent' }, expectSender: ['terminalSessionOpened'] });
      const newId = recorded.sender.find((m) => m.type === 'terminalSessionOpened')?.agentId;
      const t = await attachTerminal({ server, agentId: newId });
      await waitForText(t, PROMPT);
      result.launchWithoutDirectory = { ...recorded, probe: await probeLaunch(t) };
      const from = mark(observer);
      sender.send({ type: 'closeAgent', id: newId });
      // 兩則都要等：agentClosed 先到，terminalSessionClosed 等 PTY 真的結束才到
      await waitFor(observer, (m) => m?.type === 'agentClosed' && m.id === newId, { from });
      await waitFor(observer, (m) => m?.type === 'terminalSessionClosed' && m.agentId === newId, { from });
      await barrier(observer);
      result.launchWithoutDirectory.closed = since(observer, from);
      t.close();
    }
    result.diagnosticsAtEnd = await step({ sender, send: { type: 'requestDiagnostics' } });
    result.fakeClaudePath = path.join('<fakebin>', 'claude.exe');
    sender.close();
    observer.close();
    return result;
  },
};
