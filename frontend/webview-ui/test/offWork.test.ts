/**
 * 關燈前的清單（src/offWork.ts）：哪些 repo 沒 commit、誰在等、誰在跑。
 *
 * Run with: npm test
 */

import { expect, test } from 'vitest';

import type { Directory } from '../../core/src/messages.js';
import type { GitReader } from '../src/offWork.js';
import { agentLines, foldersToCheck, uncommittedRepos } from '../src/offWork.js';

const agent = (id: number, over = {}) => ({
  id,
  isActive: false,
  isSubagent: false,
  parentAgentId: null,
  bubbleType: null,
  ...over,
});

test('在等使用者的不算還在跑；閒著的不列；小幫手還在跑算它的主 agent', () => {
  const { waiting, running } = agentLines({
    characters: [
      agent(1),
      agent(2, { isActive: true }),
      agent(3, { isActive: true }),
      agent(4, { isActive: true, bubbleType: 'permission' }),
      agent(5),
      agent(-1, { isActive: true, isSubagent: true, parentAgentId: 5 }),
    ],
    tools: {
      2: [{ toolId: 'a', status: '執行：npm test', done: false }],
      3: [{ toolId: 'b', status: '等你回答', done: false }],
    },
  });
  expect(waiting).toEqual([
    { id: 3, detail: '在問你問題' },
    { id: 4, detail: '等你核准' },
  ]);
  expect(running).toEqual([
    { id: 2, detail: '執行：npm test' },
    { id: 5, detail: '小幫手還在跑' },
  ]);
});

test('不看沒用過的偵測 repo 與對話資料夾；同一個資料夾只查一次', () => {
  const directories: Directory[] = [
    { name: 'shop', path: 'C:\\work\\shop', source: 'user' },
    { name: 'old', path: 'C:\\work\\old', source: 'detected' },
    { name: 'used', path: 'C:\\work\\used', source: 'detected', lastUsed: 1 },
    { name: '💬', path: 'C:\\chats\\1', source: 'user' },
  ];
  const folders = foldersToCheck({
    directories,
    agentFolders: ['c:/work/shop/', 'C:\\work\\wt\\feature'],
    isChatFolder: (path) => path.startsWith('C:\\chats'),
  });
  expect(folders).toEqual([
    { name: 'shop', path: 'C:\\work\\shop' },
    { name: 'used', path: 'C:\\work\\used' },
    { name: 'feature', path: 'C:\\work\\wt\\feature' },
  ]);
});

test('乾淨的不列、同一個 repo 列一次、不是 repo 的看底下、查不到的照實說', async () => {
  const outside = 'fatal: not a git repository (or any of the parent directories): .git';
  const status: Record<string, { root: string; changes: unknown[] } | string> = {
    '/clean': { root: '/clean', changes: [] },
    '/shop': { root: '/shop', changes: [1, 2] },
    '/shop/web': { root: '/shop', changes: [1, 2] },
    '/parent': outside,
    '/plain': outside,
    '/broken': 'fatal: index file corrupt',
  };
  const git: GitReader = {
    status: (dir) => {
      const answer = status[dir];
      return typeof answer === 'string' ? Promise.reject(answer) : Promise.resolve(answer);
    },
    repos: (dir) =>
      Promise.resolve(
        dir === '/parent'
          ? [
              { name: 'a', path: '/parent/a', changes: 3 },
              { name: 'b', path: '/parent/b', changes: 0 },
            ]
          : [],
      ),
  };
  const folders = Object.keys(status).map((path) => ({ name: path.slice(1), path }));
  expect(await uncommittedRepos({ folders, git })).toEqual([
    { name: 'shop', path: '/shop', changes: 2 },
    { name: 'a', path: '/parent/a', changes: 3 },
    { name: 'broken', path: '/broken', changes: null },
  ]);
});
