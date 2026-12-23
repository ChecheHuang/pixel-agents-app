import { describe, expect, it } from 'vitest';

import { formatResetTime, usagePanelView } from '../src/usage/usagePanelView.js';

// Local times, so the wording doesn't depend on the machine's time zone.
const NOW = new Date(2026, 11, 10, 9, 0);
const secondsAt = (date: Date) => date.getTime() / 1000;

describe('usagePanelView', () => {
  it('shows the share used and the reset time of day', () => {
    const resetAt = new Date(2026, 11, 10, 17, 30);
    expect(
      usagePanelView({ window: { usedPercentage: 18.4, resetsAt: secondsAt(resetAt) }, now: NOW }),
    ).toEqual({ used: 18, usedText: '已用 18%', reset: '下午 5:30 重置' });
  });

  it('adds the date when the reset is not today', () => {
    const resetAt = new Date(2026, 11, 12, 14, 0);
    expect(formatResetTime({ resetAt, now: NOW })).toBe('12/12 下午 2:00');
  });

  it('keeps the share within 0-100', () => {
    const resetsAt = secondsAt(new Date(2026, 11, 10, 10, 0));
    expect(usagePanelView({ window: { usedPercentage: 130, resetsAt }, now: NOW }).used).toBe(100);
    expect(usagePanelView({ window: { usedPercentage: -5, resetsAt }, now: NOW }).used).toBe(0);
  });

  it('counts a window past its reset time as reset', () => {
    const resetsAt = secondsAt(new Date(2026, 11, 10, 8, 0));
    expect(usagePanelView({ window: { usedPercentage: 90, resetsAt }, now: NOW })).toEqual({
      used: 0,
      usedText: '已用 0%',
      reset: '已重置，等下一次更新',
    });
  });

  it('says there is no data before the first report', () => {
    expect(usagePanelView({ window: undefined, now: NOW })).toEqual({
      used: null,
      usedText: '',
      reset: '尚無資料',
    });
  });
});
