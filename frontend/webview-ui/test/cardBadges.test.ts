import { describe, expect, it } from 'vitest';

import { cardBadges, isExternalAgent } from '../src/cardBadges.js';
import { EMPTY_NAMES } from '../src/displayNames.js';

const names = {
  ...EMPTY_NAMES,
  agents: { 2: { name: 'reviewer' } },
  titles: { 3: '修正登入流程的錯誤' },
};
const texts = (badges: { text: string }[]) => badges.map((badge) => badge.text);

describe('card badges', () => {
  it('shows nothing for an agent the host knows nothing about', () => {
    expect(cardBadges({ badges: undefined, isExternal: false, names })).toEqual([]);
    expect(cardBadges({ badges: { pages: 0 }, isExternal: false, names })).toEqual([]);
  });

  it('counts the images an agent made, as a tag the host can act on', () => {
    const shown = cardBadges({ badges: { images: 3 }, isExternal: false, names });
    expect(texts(shown)).toEqual(['🖼3']);
    expect(shown[0].kind).toBe('images');
    expect(cardBadges({ badges: { images: 0 }, isExternal: false, names })).toEqual([]);
  });

  it('says first that the usage limit stopped it', () => {
    const shown = cardBadges({
      badges: { pages: 1 },
      isExternal: false,
      names,
      usageLimit: '等額度重置 15:05',
    });
    expect(texts(shown)).toEqual(['等額度重置 15:05', '📄1']);
    expect(shown[0].tone).toBe('limit');
  });

  it('lists the tags in order: outside, pages, browser, linked, handed from, handed to', () => {
    const badges = {
      pages: 3,
      browserBusy: true,
      host: { short: 'VS Code', full: 'VS Code：C:\\work\\app' },
      linkedWith: 2,
      handedFrom: [3],
      handedTo: [2],
    };
    const shown = cardBadges({ badges, isExternal: true, names });
    expect(texts(shown)).toEqual(['🔒 VS Code', '📄3', '🌐', '⇄revi', '←修正登入', '→revi']);
    expect(shown.map((badge) => badge.tone)).toEqual([
      'external',
      'info',
      'busy',
      'link',
      'link',
      'link',
    ]);
    expect(shown[0].title).toBe('VS Code：C:\\work\\app');
    expect(shown[1].title).toBe('有 3 個頁面（點這個 session 看）');
    expect(shown[3].title).toContain('跟 reviewer 連結對話中');
    expect(shown[4].title).toMatch(/^修正登入流程的錯誤 交給它的/);
  });

  it('says "outside" until the host knows what an outside agent runs in', () => {
    const [tag] = cardBadges({ badges: undefined, isExternal: true, names });
    expect(tag.text).toBe('🔒 外部');
    expect(tag.title).toContain('這裡進不去它的終端機');
  });

  it('ignores a host label for an agent with a terminal here', () => {
    const badges = { host: { short: 'VS Code', full: 'VS Code' } };
    expect(cardBadges({ badges, isExternal: false, names })).toEqual([]);
  });

  it('names an unnamed agent by number, and work from outside the app as Desktop', () => {
    const shown = cardBadges({
      badges: { handedFrom: [null, 9] },
      isExternal: false,
      names,
    });
    expect(texts(shown)).toEqual(['←Desktop', '←#9']);
    expect(shown[1].title).toMatch(/^Agent 9 /);
  });

  it('shows at most two hand-overs each way', () => {
    const shown = cardBadges({
      badges: { handedFrom: [4, 5, 6], handedTo: [7, 8, 9] },
      isExternal: false,
      names,
    });
    expect(texts(shown)).toEqual(['←#4', '←#5', '→#7', '→#8']);
  });

  it('counts an agent as outside only where terminals exist', () => {
    expect(isExternalAgent({ agentId: 1, terminalAgentIds: [1] })).toBe(false);
    expect(isExternalAgent({ agentId: 2, terminalAgentIds: [1] })).toBe(true);
    expect(isExternalAgent({ agentId: 2, terminalAgentIds: null })).toBe(false);
  });
});
