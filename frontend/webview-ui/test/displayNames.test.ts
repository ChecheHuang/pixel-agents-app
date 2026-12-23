import { describe, expect, it } from 'vitest';

import {
  cardLabel,
  cardTooltip,
  EMPTY_NAMES,
  officeTag,
  rowTitle,
  rowWhere,
  sameEntries,
  titlesOf,
} from '../src/displayNames.js';

describe('agent names', () => {
  it('labels a card with its given name, else its title, else its number', () => {
    const names = {
      ...EMPTY_NAMES,
      agents: { 1: { name: 'api', folder: 'server' }, 2: { folder: 'web' } },
      titles: { 2: 'Fix the build' },
    };
    expect(cardLabel({ agentId: 1, names })).toEqual({ name: 'api', folder: 'server' });
    expect(cardLabel({ agentId: 2, names })).toEqual({ name: 'Fix the build', folder: 'web' });
    expect(cardLabel({ agentId: 3, names })).toEqual({ name: 'Agent 3', folder: null });
  });

  it('shows the folder line only when it says something the name does not', () => {
    const names = { ...EMPTY_NAMES, agents: { 1: { name: 'demo', folder: 'demo' } } };
    expect(cardLabel({ agentId: 1, names })).toEqual({ name: 'demo', folder: null });
    expect(cardTooltip({ name: 'demo', folder: null })).toBe('demo');
    expect(cardTooltip({ name: 'api', folder: 'server' })).toBe('api\n資料夾：server');
  });

  it('tags named agents, and every agent running outside the app', () => {
    expect(officeTag({ names: { name: 'api' }, isExternal: false })).toBe('api');
    expect(officeTag({ names: undefined, isExternal: false })).toBeNull();
    expect(officeTag({ names: { name: 'api', host: 'VS Code' }, isExternal: true })).toBe('🔒 api');
    expect(officeTag({ names: { host: 'VS Code' }, isExternal: true })).toBe('🔒 VS Code');
    expect(officeTag({ names: undefined, isExternal: true })).toBe('🔒 外部');
  });

  it("lists a conversation under the user's name for it", () => {
    expect(rowTitle({ title: 'Fix the build', chosen: 'release' })).toBe('release');
    expect(rowTitle({ title: 'Fix the build', chosen: undefined })).toBe('Fix the build');
  });

  it("doesn't repeat a chat's title as its Directory", () => {
    expect(rowWhere({ where: '💬 Hello', title: 'Hello' })).toBe('💬 對話');
    expect(rowWhere({ where: '💬 Hello', title: 'Other' })).toBe('💬 Hello');
    expect(rowWhere({ where: 'app', title: 'app' })).toBe('app');
    expect(rowWhere({ where: undefined, title: 'x' })).toBeUndefined();
  });

  it('reads running agents’ titles off a conversation listing', () => {
    const titles = titlesOf([
      { conversations: [{ agentId: 1, title: 'One' }, { title: 'Past' }] },
      { conversations: [{ agentId: 2, title: 'Two' }] },
    ]);
    expect(titles).toEqual({ 1: 'One', 2: 'Two' });
    expect(sameEntries(titles, { 1: 'One', 2: 'Two' })).toBe(true);
    expect(sameEntries(titles, { 1: 'One' })).toBe(false);
  });
});
