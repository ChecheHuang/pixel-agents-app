// 有 hook 時的外部 agent：照 Claude 的 hook 腳本 POST 事件（SessionStart 先記著，等確認事件才建立 agent），
// 同時寫對話紀錄（hook 收到後，工具畫面以 hook 為準，子 agent 仍以紀錄為準）。
import fs from 'node:fs';
import path from 'node:path';

import { appendRecords, backdate, describeFileProgress, hookEvents, postHook, records, transcriptPathFor } from '../lib/claude.mjs';
import { act, handshake, openOffice, step } from '../lib/office.mjs';

const SESSION = '55555555-5555-4555-8555-555555555555';
const SESSION_AFTER_CLEAR = '66666666-6666-4666-8666-666666666666';
const SESSION_TRANSIENT = '77777777-7777-4777-8777-777777777777';
const SESSION_UNTRACKED = '88888888-8888-4888-8888-888888888888';
const SESSION_LONELY = '99999999-9999-4999-8999-999999999999';
const SESSION_ELSEWHERE = 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb';
/** 對話紀錄的修改時間往前調多久：超過外部掃描的 2 分鐘門檻，確保 agent 是被 hook 建立、不是被掃描搶先收走 */
const BACKDATE_SECONDS = 600;
/** SessionEnd(clear) 之後等 SessionStart 的寬限（SESSION_END_GRACE_MS 2 秒） */
const CLEAR_GRACE_TIMEOUT_MS = 6_000;

export default {
  name: 'agent-hooks',
  description:
    'hook 驅動的外部 agent：SessionStart（暫存）→ UserPromptSubmit（忽略）→ PreToolUse 確認並建立 → PermissionRequest → PostToolUse → Task 子 agent（紀錄＋SubagentStart／SubagentStop）→ Stop → Notification(idle_prompt／permission_prompt) → /clear 換 session → SessionEnd(exit)；短命 session、「監看工坊外的 session」關著時別的資料夾的 session 不建立、開著（預設）會建立；clear 後沒等到 SessionStart 的寬限逾時',
  async run(ctx) {
    const dirs = ctx.home();
    ctx.normalizer.keep(SESSION, SESSION_AFTER_CLEAR, SESSION_TRANSIENT, SESSION_UNTRACKED, SESSION_LONELY, SESSION_ELSEWHERE);
    const server = await ctx.start(dirs);
    const observer = await openOffice({ server });
    await handshake(observer);

    const cwd = dirs.home;
    const file = transcriptPathFor({ home: dirs.home, cwd, sessionId: SESSION });
    const r = records({ sessionId: SESSION, cwd });
    appendRecords(file, [r.userPrompt('Fix the build'), r.lastPrompt('Fix the build')]);
    backdate(file, BACKDATE_SECONDS);
    const hook = hookEvents({ sessionId: SESSION, transcriptPath: file, cwd });
    const bashInput = { command: 'npm run build', description: 'Build' };
    const taskInput = { description: 'Find the bug', subagent_type: 'Explore', prompt: 'find it' };

    const timeline = [];
    const run = async (label, action, options = {}) => {
      timeline.push({ label, messages: await act({ conn: observer, action, ...options }) });
    };
    const post = (event) => async () => {
      const response = await postHook({ server, event });
      if (response.status !== 200) throw new Error(`hook POST 回 ${response.status}`);
    };

    await run('SessionStart（只先記著，不建立 agent）', post(hook.sessionStart('startup')));
    await run('UserPromptSubmit（不處理）', post(hook.userPromptSubmit('Fix the build')));
    await run('PreToolUse Bash（確認 session、建立 agent）', post(hook.preToolUse('Bash', bashInput)), {
      until: ['agentCreated', 'agentToolStart', ['agentStatus', 2]],
    });
    await run(
      '對話紀錄寫入同一個 Bash（hook 已送過工具畫面）',
      () => appendRecords(file, [r.toolUse({ id: 'toolu_H1', name: 'Bash', input: bashInput })]),
      { until: ['agentStatus'] },
    );
    await run('PermissionRequest', post(hook.permissionRequest('Bash', bashInput)), { until: ['agentToolPermission'] });
    await run('PostToolUse', post(hook.postToolUse('Bash', bashInput)), { until: ['agentToolDone'] });
    await run('對話紀錄寫入 Bash 的結果', () => appendRecords(file, [r.toolResult({ id: 'toolu_H1' })]));
    await run('PreToolUse Task', post(hook.preToolUse('Task', taskInput)), { until: ['agentStatus'] });
    await run(
      '對話紀錄寫入 Task（子 agent 一律以紀錄為準）',
      () => appendRecords(file, [r.toolUse({ id: 'toolu_T9', name: 'Task', input: taskInput })]),
      { until: ['agentToolStart'] },
    );
    await run('SubagentStart', post(hook.subagentStart('Explore')), { until: ['subagentToolStart'] });
    await run('PermissionRequest（子 agent 進行中）', post(hook.permissionRequest('Bash', bashInput)), {
      until: ['agentToolPermission', 'subagentToolPermission'],
    });
    await run('SubagentStop', post(hook.subagentStop('Explore')), { until: ['subagentClear'] });
    await run('對話紀錄寫入 Task 結果', () => appendRecords(file, [r.toolResult({ id: 'toolu_T9', content: 'found it' })]), {
      until: ['agentToolDone'],
    });
    await run('PostToolUse Task', post(hook.postToolUse('Task', taskInput)), { until: ['agentToolDone'] });
    await run('Stop', post(hook.stop()), { until: ['agentStatus'] });
    await run('Notification idle_prompt', post(hook.notification('idle_prompt', 'Claude is waiting for your input')), {
      until: ['agentStatus'],
    });
    await run('Notification permission_prompt', post(hook.notification('permission_prompt', 'Claude needs your permission')), {
      until: ['agentToolPermission'],
    });
    await run('Notification 其他類型（忽略）', post(hook.notification('auth_success', 'ok')));

    // /clear：SessionEnd(clear) 再來 SessionStart(clear) 帶新的 session，agent 沿用、改看新的紀錄檔
    const clearedFile = transcriptPathFor({ home: dirs.home, cwd, sessionId: SESSION_AFTER_CLEAR });
    appendRecords(clearedFile, [records({ sessionId: SESSION_AFTER_CLEAR, cwd }).userPrompt('/clear')]);
    backdate(clearedFile, BACKDATE_SECONDS);
    const cleared = hookEvents({ sessionId: SESSION_AFTER_CLEAR, transcriptPath: clearedFile, cwd });
    await run('SessionEnd reason=clear', post(hook.sessionEnd('clear')), { until: ['agentStatus'] });
    // 接手之後 server 才開始讀新的紀錄檔，第二組訊息是讀到檔案時才送的（比 POST 的回應晚）
    await run('SessionStart source=clear（新 session 接手同一個 agent）', post(cleared.sessionStart('clear')), {
      until: [['agentToolsClear', 2], ['agentStatus', 2]],
    });
    await run('新 session 的 PreToolUse', post(cleared.preToolUse('Read', { file_path: path.join(cwd, 'a.txt') })), {
      until: ['agentToolStart', 'agentStatus'],
    });
    const diagnostics = describeFileProgress(await step({ sender: observer, send: { type: 'requestDiagnostics' } }));
    await run('SessionEnd reason=exit（agent 離開）', post(cleared.sessionEnd('exit')), { until: ['agentClosed'] });

    // 短命 session：SessionStart 後直接 SessionEnd，從頭到尾不建立
    const transientFile = transcriptPathFor({ home: dirs.home, cwd, sessionId: SESSION_TRANSIENT });
    appendRecords(transientFile, [records({ sessionId: SESSION_TRANSIENT, cwd }).userPrompt('hi')]);
    backdate(transientFile, BACKDATE_SECONDS);
    const transient = hookEvents({ sessionId: SESSION_TRANSIENT, transcriptPath: transientFile, cwd });
    await run('短命 session：SessionStart', post(transient.sessionStart('startup')));
    await run('短命 session：SessionEnd（丟掉暫存）', post(transient.sessionEnd('other')));
    await run('短命 session 之後才來的 Stop（沒有 agent，不建立）', post(transient.stop()));

    // 不在監看範圍的資料夾：「監看工坊外的 session」關著時不建立。這個設定預設是開的，先關掉
    const setting = async (label, enabled) => {
      const recorded = await step({ sender: observer, send: { type: 'setWatchAllSessions', enabled } });
      timeline.push({ label, messages: recorded.sender });
    };
    await setting('setWatchAllSessions false', false);
    const otherCwd = path.join(dirs.home, 'work', 'proj');
    const untrackedFile = transcriptPathFor({ home: dirs.home, cwd: otherCwd, sessionId: SESSION_UNTRACKED });
    appendRecords(untrackedFile, [records({ sessionId: SESSION_UNTRACKED, cwd: otherCwd }).userPrompt('elsewhere')]);
    backdate(untrackedFile, BACKDATE_SECONDS);
    const untracked = hookEvents({ sessionId: SESSION_UNTRACKED, transcriptPath: untrackedFile, cwd: otherCwd });
    await run('未監看資料夾：SessionStart', post(untracked.sessionStart('startup')));
    await run('未監看資料夾：PreToolUse（不建立）', post(untracked.preToolUse('Bash', bashInput)));

    // 打開（預設值）：同一個資料夾裡新的 session 會建立
    await setting('setWatchAllSessions true', true);
    const elsewhereFile = transcriptPathFor({ home: dirs.home, cwd: otherCwd, sessionId: SESSION_ELSEWHERE });
    appendRecords(elsewhereFile, [records({ sessionId: SESSION_ELSEWHERE, cwd: otherCwd }).userPrompt('elsewhere, watched')]);
    backdate(elsewhereFile, BACKDATE_SECONDS);
    const elsewhere = hookEvents({ sessionId: SESSION_ELSEWHERE, transcriptPath: elsewhereFile, cwd: otherCwd });
    await run('監看全部：別的資料夾 SessionStart', post(elsewhere.sessionStart('startup')));
    await run('監看全部：別的資料夾 PreToolUse（建立）', post(elsewhere.preToolUse('Bash', bashInput)), {
      until: ['agentCreated', 'agentToolStart', ['agentStatus', 2]],
    });
    await run('監看全部：別的資料夾 SessionEnd reason=exit', post(elsewhere.sessionEnd('exit')), { until: ['agentClosed'] });

    // 第二個 agent：SessionEnd(clear) 之後一直沒等到 SessionStart，寬限 2 秒後移除
    const lonelyFile = transcriptPathFor({ home: dirs.home, cwd, sessionId: SESSION_LONELY });
    appendRecords(lonelyFile, [records({ sessionId: SESSION_LONELY, cwd }).userPrompt('hello')]);
    backdate(lonelyFile, BACKDATE_SECONDS);
    const lonely = hookEvents({ sessionId: SESSION_LONELY, transcriptPath: lonelyFile, cwd });
    await run('另一個 session：SessionStart', post(lonely.sessionStart('startup')));
    await run('另一個 session：Stop（確認並建立）', post(lonely.stop()), { until: ['agentCreated', ['agentStatus', 2]] });
    await run('另一個 session：SessionEnd reason=clear，之後沒有 SessionStart', post(lonely.sessionEnd('clear')), {
      until: ['agentClosed'],
      timeoutMs: CLEAR_GRACE_TIMEOUT_MS,
    });

    observer.close();
    return {
      timeline,
      diagnostics,
      transcriptFilesKept: fs.readdirSync(path.dirname(file)).sort(),
    };
  },
};
