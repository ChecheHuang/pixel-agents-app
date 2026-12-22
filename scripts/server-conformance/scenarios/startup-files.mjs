// 啟動時寫到家目錄的檔案：token、server.json、servers/<pid>-<port>.json；
// 使用者原本的 ~/.claude/settings.json 在還沒同意安裝 hook 前不能被動到；
// 重開後 token 不變、上一個（已死）server 的登記檔被清掉。
import fs from 'node:fs';
import path from 'node:path';

import { snapshotFile, snapshotTree } from '../lib/files.mjs';

const UUID_TOKEN = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

/** 使用者自己的 Claude 設定：一個自己的 hook、一個狀態列、其他設定 */
export const USER_CLAUDE_SETTINGS = {
  theme: 'dark',
  permissions: { allow: ['Bash(npm test)'] },
  hooks: {
    PreToolUse: [{ matcher: 'Bash', hooks: [{ type: 'command', command: 'echo user-pre-tool-hook' }] }],
    Stop: [{ hooks: [{ type: 'command', command: 'echo user-stop-hook' }] }],
  },
  statusLine: { type: 'command', command: 'echo user-status-line' },
};

export default {
  name: 'startup-files',
  description:
    '首次啟動在 ~/.pixel-agents 寫出的檔案（standalone-token、server.json、servers/ 登記檔）與內容；未同意前不動 ~/.claude/settings.json；強制結束後重開 token 不變、死掉的登記檔被清掉',
  async run(ctx) {
    const dirs = ctx.home();
    const claudeSettings = path.join(dirs.home, '.claude', 'settings.json');
    fs.mkdirSync(path.dirname(claudeSettings), { recursive: true });
    const originalSettingsText = `${JSON.stringify(USER_CLAUDE_SETTINGS, null, 2)}\n`;
    fs.writeFileSync(claudeSettings, originalSettingsText);

    const first = await ctx.start(dirs);
    const pixelAgentsDir = path.join(dirs.home, '.pixel-agents');
    const tokenText = fs.readFileSync(path.join(pixelAgentsDir, 'standalone-token'), 'utf8');
    const afterFirstStart = {
      tokenFile: {
        isUuidV4: UUID_TOKEN.test(tokenText.trim()),
        endsWithNewline: tokenText.endsWith('\n'),
      },
      pixelAgentsDir: snapshotTree(pixelAgentsDir),
      claudeSettingsUnchanged: fs.readFileSync(claudeSettings, 'utf8') === originalSettingsText,
      claudeDir: snapshotTree(path.join(dirs.home, '.claude')),
    };

    // 工坊關 server 的方式就是直接結束程序（Windows 上沒有 SIGTERM 可以收）
    await first.stop();
    const second = await ctx.start(dirs);
    const registry = fs.readdirSync(path.join(pixelAgentsDir, 'servers')).sort();
    const afterRestart = {
      tokenUnchanged: second.token === first.token,
      registryFiles: registry.map((name) =>
        name === `${second.pid}-${second.port}.json` ? '<目前這個 server>' : name === `${first.pid}-${first.port}.json` ? '<上一個（已結束）的 server>' : name,
      ),
      serverJsonPointsAtNewServer: (() => {
        const record = snapshotFile(path.join(pixelAgentsDir, 'server.json'));
        return record?.pid === second.pid && record?.port === second.port;
      })(),
      claudeSettingsUnchanged: fs.readFileSync(claudeSettings, 'utf8') === originalSettingsText,
    };
    return { afterFirstStart, afterRestart };
  },
};
