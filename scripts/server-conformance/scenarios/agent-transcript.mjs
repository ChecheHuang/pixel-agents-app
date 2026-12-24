// 只靠對話紀錄檔偵測到的外部 agent（沒有 hook）：Claude 在別的終端機跑，
// server 從 ~/.claude/projects/<cwd 的資料夾名>/ 發現新的 .jsonl，逐行解析出狀態與工具。
// 另外涵蓋狀態列橋接回報的 context 與用量、診斷、重連時補送狀態、關掉後不再收回、重開 server 後還原。
import fs from 'node:fs';
import path from 'node:path';

import { appendRecords, describeFileProgress, postStatusLine, records, transcriptPathFor, usage } from '../lib/claude.mjs';
import { snapshotFile } from '../lib/files.mjs';
import { act, barrier, handshake, mark, openOffice, quiet, readOnlyBarrier, since, step, waitForType } from '../lib/office.mjs';

const SESSION_A = '33333333-3333-4333-8333-333333333333';
const SESSION_B = '44444444-4444-4444-8444-444444444444';
/** 外部 session 掃描每 3 秒一次（EXTERNAL_SCAN_INTERVAL_MS） */
const SCAN_TIMEOUT_MS = 10_000;
/** 沒有 hook 時，非豁免工具開始後 7 秒還沒結束就當成在等權限（PERMISSION_TIMER_DELAY_MS） */
const PERMISSION_TIMEOUT_MS = 12_000;
/** 純文字回覆後 5 秒沒新資料就當成這輪結束（TEXT_IDLE_DELAY_MS） */
const TEXT_IDLE_TIMEOUT_MS = 10_000;
/** 確認「關掉的 agent 不會被掃描收回」要等超過一次掃描 */
const NO_READOPT_QUIET_MS = 4_000;
const RESETS_AT_FIVE_HOUR = 1_900_000_000;
const RESETS_AT_SEVEN_DAY = 1_900_500_000;

const isWaiting = (id) => (m) => m?.type === 'agentStatus' && m.id === id && m.status === 'waiting';

export default {
  name: 'agent-transcript',
  description:
    '沒有 hook 時，從對話紀錄檔偵測外部 agent：建立、工具開始／結束、7 秒權限推測、子 agent（Task＋agent_progress）、turn_duration 收尾、純文字回覆 5 秒閒置、usage 推算 context；狀態列橋接 POST 的 context 與用量（唯讀分頁看不到用量、重複回報不重送）；診斷；新分頁補送狀態；關掉後不再收回；重開 server 後還原外部 agent',
  async run(ctx) {
    const dirs = ctx.home();
    ctx.normalizer.keep(SESSION_A, SESSION_B);
    let server = await ctx.start(dirs);
    const observer = await openOffice({ server });
    await handshake(observer);
    const readOnly = await openOffice({ server, withToken: false });
    await handshake(readOnly, { privileged: false });

    // server 的 cwd 就是家目錄，所以這個資料夾本來就在監看範圍
    const cwd = dirs.home;
    const fileA = transcriptPathFor({ home: dirs.home, cwd, sessionId: SESSION_A });
    const a = records({ sessionId: SESSION_A, cwd });
    const timeline = [];
    const run = async (label, action, options = {}) => {
      timeline.push({ label, messages: await act({ conn: observer, action, ...options }) });
    };

    await run(
      '寫出新的對話紀錄（使用者提問＋Bash 工具），等掃描發現',
      () =>
        appendRecords(fileA, [
          a.userPrompt('Run the tests'),
          a.lastPrompt('Run the tests'),
          a.toolUse({ id: 'toolu_A1', name: 'Bash', input: { command: 'npm test', description: 'Run tests' }, usage: usage({ input: 1000, cacheRead: 29000 }) }),
        ]),
      { until: ['agentCreated', 'agentToolStart'], timeoutMs: SCAN_TIMEOUT_MS },
    );
    await run('工具結果', () => appendRecords(fileA, [a.toolResult({ id: 'toolu_A1' })]), { until: ['agentToolDone'] });
    await run(
      '另一個 Bash 一直沒有結果（7 秒後推測在等權限）',
      () =>
        appendRecords(fileA, [
          a.toolUse({ id: 'toolu_A2', name: 'Bash', input: { command: 'rm -rf build' }, usage: usage({ input: 500, cacheRead: 40000 }) }),
        ]),
      { until: ['agentToolStart', 'agentToolPermission'], timeoutMs: PERMISSION_TIMEOUT_MS },
    );
    await run('等權限的工具有了結果', () => appendRecords(fileA, [a.toolResult({ id: 'toolu_A2' })]), { until: ['agentToolDone'] });
    await run(
      '讀檔工具（豁免權限推測）',
      () => appendRecords(fileA, [a.toolUse({ id: 'toolu_A3', name: 'Read', input: { file_path: path.join(cwd, 'README.md') } })]),
      { until: ['agentToolStart'] },
    );
    await run('讀檔結果', () => appendRecords(fileA, [a.toolResult({ id: 'toolu_A3' })]), { until: ['agentToolDone'] });
    await run(
      '子 agent：Task 工具',
      () => appendRecords(fileA, [a.toolUse({ id: 'toolu_T1', name: 'Task', input: { description: 'Explore code', subagent_type: 'Explore', prompt: 'look around' } })]),
      { until: ['agentToolStart'] },
    );
    await run(
      '子 agent 用工具（agent_progress）',
      () => appendRecords(fileA, [a.subagentToolUse({ parentId: 'toolu_T1', id: 'toolu_S1', name: 'Grep', input: { pattern: 'TODO' } })]),
      { until: ['subagentToolStart'] },
    );
    await run(
      '子 agent 的工具結果',
      () => appendRecords(fileA, [a.subagentToolResult({ parentId: 'toolu_T1', id: 'toolu_S1' })]),
      { until: ['subagentToolDone'] },
    );
    await run('Task 結束', () => appendRecords(fileA, [a.toolResult({ id: 'toolu_T1', content: 'explored' })]), { until: ['agentToolDone'] });
    await run('turn_duration（這輪結束）', () => appendRecords(fileA, [a.turnDuration()]), { until: [isWaiting(1)] });
    await run(
      '新的提問、只有文字回覆（5 秒沒動靜就算結束）',
      () => appendRecords(fileA, [a.userPrompt('Thanks'), a.assistantText('You are welcome', usage({ input: 10, cacheRead: 45000 }))]),
      { until: [isWaiting(1)], timeoutMs: TEXT_IDLE_TIMEOUT_MS },
    );

    // ── 狀態列橋接：context 百分比與方案用量 ──
    const statusLineBody = {
      session_id: SESSION_A,
      context_window: { used_percentage: 42.5, context_window_size: 200_000 },
      rate_limits: {
        five_hour: { used_percentage: 12.5, resets_at: RESETS_AT_FIVE_HOUR },
        seven_day: { used_percentage: 64, resets_at: RESETS_AT_SEVEN_DAY },
      },
    };
    const usageSteps = [];
    for (const [label, expected] of [
      ['狀態列第一次回報', ['usageLimits', 'agentContextUsage']],
      ['同樣內容再回報一次（不重送用量）', []],
    ]) {
      const from = mark(observer);
      const readOnlyFrom = mark(readOnly);
      const response = await postStatusLine({ server, body: statusLineBody });
      for (const type of expected) await waitForType(observer, type, { from });
      await quiet(observer);
      await readOnlyBarrier(readOnly);
      usageSteps.push({ label, status: response.status, privileged: since(observer, from), readOnly: since(readOnly, readOnlyFrom) });
    }
    {
      const from = mark(observer);
      const readOnlyFrom = mark(readOnly);
      const changed = { ...statusLineBody, rate_limits: { ...statusLineBody.rate_limits, five_hour: { used_percentage: 99, resets_at: RESETS_AT_FIVE_HOUR } } };
      await postStatusLine({ server, body: changed });
      await waitForType(observer, 'usageLimits', { from });
      await quiet(observer);
      await readOnlyBarrier(readOnly);
      usageSteps.push({ label: '用量變了', privileged: since(observer, from), readOnly: since(readOnly, readOnlyFrom) });
    }
    const usageFile = snapshotFile(path.join(dirs.home, '.pixel-agents', 'usage-limits.json'));

    const diagnostics = describeFileProgress(await step({ sender: observer, send: { type: 'requestDiagnostics' } }));

    // 新分頁：existingAgents 之後補送每個 agent 目前的狀態
    const lateTab = await openOffice({ server });
    const lateTabBurst = (await handshake(lateTab)).filter(
      (m) => !['characterSpritesLoaded', 'petSpritesLoaded', 'floorTilesLoaded', 'wallTilesLoaded', 'carpetTilesLoaded', 'furnitureAssetsLoaded', 'characterProfilesLoaded'].includes(m?.type),
    );
    lateTab.close();

    // 第二個 session（重開 server 後要還原的那個）
    const fileB = transcriptPathFor({ home: dirs.home, cwd, sessionId: SESSION_B });
    const b = records({ sessionId: SESSION_B, cwd });
    // 一輪完整做完（工具＋turn_duration），最後的狀態不靠計時器
    await run(
      '第二個 session 出現（一輪已經做完）',
      () =>
        appendRecords(fileB, [
          b.userPrompt('Second task'),
          b.toolUse({ id: 'toolu_B1', name: 'Read', input: { file_path: path.join(cwd, 'b.txt') } }),
          b.toolResult({ id: 'toolu_B1' }),
          b.turnDuration(),
        ]),
      { until: ['agentCreated', isWaiting(2), 'agentToolDone'], timeoutMs: SCAN_TIMEOUT_MS },
    );

    // 關掉第一個（外部 agent：從辦公室移除，並在冷卻時間內不再收回）
    const closeStep = await step({ sender: observer, send: { type: 'closeAgent', id: 1 } });
    const afterClose = await act({
      conn: observer,
      action: () => appendRecords(fileA, [a.userPrompt('still typing')]),
      quietMs: NO_READOPT_QUIET_MS,
    });
    const agentsFile = snapshotFile(path.join(dirs.home, '.pixel-agents', 'standalone-state.json'));
    observer.close();
    readOnly.close();

    // 重開 server：還在的外部 agent 從存檔還原
    await server.stop();
    server = await ctx.start(dirs);
    const restored = await openOffice({ server });
    const restoredBurst = (await handshake(restored)).filter((m) =>
      ['cardOrderLoaded', 'existingAgents', 'agentStatus', 'agentToolStart', 'agentContextUsage', 'agentTeamInfo', 'terminalSessionOpened'].includes(m?.type),
    );
    await barrier(restored);
    restored.close();

    return {
      timeline,
      usageSteps,
      usageFile,
      diagnostics,
      lateTabBurst,
      closeStep,
      afterCloseNoReadoption: afterClose,
      pixelAgentsFiles: fs.readdirSync(path.join(dirs.home, '.pixel-agents')).sort(),
      agentsFile,
      restoredBurst,
    };
  },
};
