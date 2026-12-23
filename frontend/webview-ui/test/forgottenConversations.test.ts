import { describe, expect, it } from 'vitest';

import type { DirectoryConversations } from '../../core/src/messages.js';
import { folderKey, withoutForgotten } from '../src/conversations/forgottenConversations.js';

const conversation = (sessionId: string) => ({ sessionId, title: sessionId, updatedAt: 0 });
const directories: DirectoryConversations[] = [
  { name: 'app', path: 'C:\\work\\app', conversations: [conversation('a1'), conversation('a2')] },
  { name: 'web', path: '/home/me/web', conversations: [conversation('w1')] },
];

describe('withoutForgotten', () => {
  it('returns the same listing when nothing was forgotten', () => {
    const forgotten = { sessionIds: new Set<string>(), folders: new Set<string>() };
    expect(withoutForgotten({ directories, forgotten })).toBe(directories);
  });

  it('drops a forgotten conversation and keeps its directory', () => {
    const forgotten = { sessionIds: new Set(['a1']), folders: new Set<string>() };
    const result = withoutForgotten({ directories, forgotten });
    expect(result.map((d) => d.conversations.map((c) => c.sessionId))).toEqual([['a2'], ['w1']]);
  });

  it('drops a forgotten folder however its path was written', () => {
    const forgotten = {
      sessionIds: new Set<string>(),
      folders: new Set([folderKey('c:/WORK/app/')]),
    };
    expect(withoutForgotten({ directories, forgotten }).map((d) => d.name)).toEqual(['web']);
  });

  it('leaves the listing it was given untouched', () => {
    const forgotten = { sessionIds: new Set(['a1']), folders: new Set<string>() };
    withoutForgotten({ directories, forgotten });
    expect(directories[0].conversations).toHaveLength(2);
  });
});
