import { describe, expect, it } from 'vitest';

import type { Directory } from '../../core/src/messages.js';
import {
  filterDirectories,
  groupByTag,
  sortDirectories,
  tagsOf,
} from '../src/conversations/folderGroups.js';

const folder = (name: string, extra: Partial<Directory> = {}): Directory => ({
  name,
  path: `C:\\work\\${name}`,
  source: 'user',
  ...extra,
});
const names = (directories: Directory[]) => directories.map((directory) => directory.name);

const app = folder('app', { tags: ['work', 'web'], lastUsed: 10 });
const blog = folder('blog', { tags: ['web'] });
const notes = folder('notes', { lastUsed: 20 });
const all = [app, blog, notes];

describe('folder lists', () => {
  it('sorts by last launch, never-used folders last in their own order', () => {
    expect(names(sortDirectories({ directories: all, sort: 'recent' }))).toEqual([
      'notes',
      'app',
      'blog',
    ]);
    expect(names(sortDirectories({ directories: all, sort: 'name' }))).toEqual(names(all));
  });

  it('groups by tag, a folder in each of its groups, the untagged last', () => {
    expect(groupByTag(all).map(({ tag, directories }) => [tag, names(directories)])).toEqual([
      ['web', ['app', 'blog']],
      ['work', ['app']],
      [null, ['notes']],
    ]);
    expect(tagsOf([notes])).toEqual([]);
  });

  it('filters by tag and by name or path, whatever the case', () => {
    expect(names(filterDirectories({ directories: all, query: ' BLO', tag: null }))).toEqual([
      'blog',
    ]);
    expect(names(filterDirectories({ directories: all, query: 'c:\\WORK', tag: 'work' }))).toEqual([
      'app',
    ]);
  });
});
