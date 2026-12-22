// hook 安裝器與狀態列橋接：寫進 ~/.claude/settings.json 的內容、使用者原本的 hook 與狀態列是否保留，
// 首次同意（install／notNow／never）的流程，與 settings.json 壞掉時拒絕動它。
import fs from 'node:fs';
import path from 'node:path';

import { snapshotTree } from '../lib/files.mjs';
import { handshake, openOffice, step } from '../lib/office.mjs';
import { USER_CLAUDE_SETTINGS } from './startup-files.mjs';

/** ~/.claude（settings.json 與備份）與 ~/.pixel-agents 裡跟 hook 有關的檔案 */
function hookFiles(home) {
  const pixelAgents = snapshotTree(path.join(home, '.pixel-agents')) ?? {};
  const relevant = Object.fromEntries(
    Object.entries(pixelAgents).filter(([name]) => name.startsWith('hooks/') || name === 'config.json'),
  );
  return { claudeDir: snapshotTree(path.join(home, '.claude')), pixelAgents: relevant };
}

function consentMessages(burst) {
  return burst.filter((message) => ['hooksStatus', 'hooksConsentRequest', 'usageBridgeStatus', 'settingsLoaded'].includes(message?.type));
}

export default {
  name: 'hooks-installer',
  description:
    '首次同意（hooksConsentRequest → install／notNow／never）、設定頁開關 hook、狀態列橋接（Usage Bars）開關；每一步 ~/.claude/settings.json 的內容（使用者自己的 hook 與 statusLine 要保留）、~/.pixel-agents/hooks 與 config.json；重開 server 後的狀態；settings.json 壞掉時不動它',
  async run(ctx) {
    // ── A：使用者原本就有自己的 hook 與狀態列 ──
    const a = ctx.home('a');
    const settingsFile = path.join(a.home, '.claude', 'settings.json');
    fs.mkdirSync(path.dirname(settingsFile), { recursive: true });
    fs.writeFileSync(settingsFile, `${JSON.stringify(USER_CLAUDE_SETTINGS, null, 2)}\n`);
    let server = await ctx.start(a);
    let sender = await openOffice({ server });
    const observer = await openOffice({ server });
    const firstBurst = consentMessages(await handshake(sender));
    await handshake(observer);

    const flow = [];
    const run = async (label, options) => {
      const recorded = await step({ sender, observer, ...options });
      flow.push({ label, ...recorded, files: hookFiles(a.home) });
    };
    await run('hooksConsentResponse install', {
      send: { type: 'hooksConsentResponse', providerId: 'claude', choice: 'install' },
      expectSender: ['hooksStatus'],
    });
    await run('setHooksEnabled false（設定頁關掉）', {
      send: { type: 'setHooksEnabled', providerId: 'claude', enabled: false },
      expectSender: ['hooksStatus'],
    });
    await run('setHooksEnabled true（設定頁打開）', {
      send: { type: 'setHooksEnabled', providerId: 'claude', enabled: true },
      expectSender: ['hooksStatus'],
    });
    await run('setHooksEnabled 未知的 provider（忽略）', {
      send: { type: 'setHooksEnabled', providerId: 'nope', enabled: false },
    });
    await run('setUsageBridgeEnabled true（Usage Bars）', {
      send: { type: 'setUsageBridgeEnabled', providerId: 'claude', enabled: true },
      expectSender: ['usageBridgeStatus'],
    });
    await run('setUsageBridgeEnabled false', {
      send: { type: 'setUsageBridgeEnabled', providerId: 'claude', enabled: false },
      expectSender: ['usageBridgeStatus'],
    });
    await run('setUsageBridgeEnabled true（再開一次，重開 server 前保持開著）', {
      send: { type: 'setUsageBridgeEnabled', providerId: 'claude', enabled: true },
      expectSender: ['usageBridgeStatus'],
    });
    sender.close();
    observer.close();

    // 已回答過同意：新分頁不再問
    sender = await openOffice({ server });
    const reconnectBurst = consentMessages(await handshake(sender));
    sender.close();

    // 重開 server：啟動時依設定重新安裝 hook
    await server.stop();
    server = await ctx.start(a);
    sender = await openOffice({ server });
    const restartBurst = consentMessages(await handshake(sender));
    const filesAfterRestart = hookFiles(a.home);
    // 關掉 Usage Bars 與 hook，看能不能恢復成使用者原本的樣子
    const cleanup = [];
    cleanup.push(await step({ sender, send: { type: 'setUsageBridgeEnabled', providerId: 'claude', enabled: false }, expectSender: ['usageBridgeStatus'] }));
    cleanup.push(await step({ sender, send: { type: 'setHooksEnabled', providerId: 'claude', enabled: false }, expectSender: ['hooksStatus'] }));
    const finalSettings = JSON.parse(fs.readFileSync(settingsFile, 'utf8'));
    sender.close();
    await server.stop();

    // ── B：首次同意選「下次再說」與「不要」 ──
    const b = ctx.home('b');
    const serverB = await ctx.start(b);
    const declineFlow = [];
    for (const choice of ['notNow', 'never']) {
      const conn = await openOffice({ server: serverB });
      const burst = consentMessages(await handshake(conn));
      const answer = await step({ sender: conn, send: { type: 'hooksConsentResponse', providerId: 'claude', choice } });
      declineFlow.push({ choice, burstBeforeAnswer: burst, answer, files: hookFiles(b.home) });
      conn.close();
    }
    const afterNever = await openOffice({ server: serverB });
    declineFlow.push({ label: '選了 never 之後的新分頁', burst: consentMessages(await handshake(afterNever)) });
    // 使用者沒有自己的狀態列：Usage Bars 才裝得上（Windows 上包不了使用者自己的狀態列，見 A 的紀錄）
    const usageBridgeWithoutUserStatusLine = [];
    for (const enabled of [true, false]) {
      const recorded = await step({
        sender: afterNever,
        send: { type: 'setUsageBridgeEnabled', providerId: 'claude', enabled },
        expectSender: ['usageBridgeStatus'],
      });
      usageBridgeWithoutUserStatusLine.push({ ...recorded, files: hookFiles(b.home) });
    }
    afterNever.close();
    await serverB.stop();

    // ── C：settings.json 不是合法 JSON：安裝要拒絕、檔案不動 ──
    const c = ctx.home('c');
    const brokenFile = path.join(c.home, '.claude', 'settings.json');
    fs.mkdirSync(path.dirname(brokenFile), { recursive: true });
    const brokenText = '{ "theme": "dark", // 有註解，不是合法 JSON\n';
    fs.writeFileSync(brokenFile, brokenText);
    const serverC = await ctx.start(c);
    const connC = await openOffice({ server: serverC });
    const burstC = consentMessages(await handshake(connC));
    const installBroken = await step({
      sender: connC,
      send: { type: 'hooksConsentResponse', providerId: 'claude', choice: 'install' },
      expectSender: ['hooksStatus'],
    });
    const brokenUntouched = fs.readFileSync(brokenFile, 'utf8') === brokenText;
    const usageBroken = await step({
      sender: connC,
      send: { type: 'setUsageBridgeEnabled', providerId: 'claude', enabled: true },
      expectSender: ['usageBridgeStatus'],
    });
    connC.close();

    return {
      withUserSettings: {
        firstBurst,
        flow,
        reconnectBurst,
        restartBurst,
        filesAfterRestart,
        cleanup,
        finalSettings,
        finalSettingsEqualsOriginal: JSON.stringify(finalSettings) === JSON.stringify(USER_CLAUDE_SETTINGS),
      },
      declineFlow,
      usageBridgeWithoutUserStatusLine,
      brokenSettings: {
        burst: burstC,
        installBroken,
        brokenUntouched,
        usageBroken,
        files: hookFiles(c.home),
      },
    };
  },
};
