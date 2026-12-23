/**
 * The desktop usage panel, read like Claude Code's `/usage`: how much of each
 * window is USED and the clock time it resets at, always on show (the bars'
 * hover-only "resets in 3d" is easy to miss). Pure: the time comes in, so the
 * wording is Node-tested.
 */

import type { UsageWindow } from '../../../core/src/messages.js';

/** One window's row in the panel. */
export interface UsagePanelView {
  /** Share USED, 0-100, for the bar's fill; null when nothing is known. */
  used: number | null;
  /** "已用 18%", or empty when nothing is known. */
  usedText: string;
  /** "下午 5:30 重置", or why there is no time. */
  reset: string;
}

const PERCENT_MAX = 100;

function isSameDay({ a, b }: { a: Date; b: Date }): boolean {
  return a.toDateString() === b.toDateString();
}

/** "下午 5:30" today, else with the date: "12/10 下午 2:00". */
export function formatResetTime({ resetAt, now }: { resetAt: Date; now: Date }): string {
  // zh-TW writes "下午5:30"; a space after 上午／下午 reads better.
  const time = resetAt
    .toLocaleTimeString('zh-TW', { hour: 'numeric', minute: '2-digit' })
    .replace(/^(上午|下午)/, '$1 ');
  if (isSameDay({ a: resetAt, b: now })) return time;
  return `${resetAt.getMonth() + 1}/${resetAt.getDate()} ${time}`;
}

/** One window's row at `now`. A window past its reset time has reset,
 *  whatever was last reported (reports come only while a session runs). */
export function usagePanelView({
  window,
  now,
}: {
  window: UsageWindow | undefined;
  now: Date;
}): UsagePanelView {
  if (!window) return { used: null, usedText: '', reset: '尚無資料' };
  const resetAt = new Date(window.resetsAt * 1000);
  if (resetAt <= now) return { used: 0, usedText: '已用 0%', reset: '已重置，等下一次更新' };
  const used = Math.min(PERCENT_MAX, Math.max(0, Math.round(window.usedPercentage)));
  return { used, usedText: `已用 ${used}%`, reset: `${formatResetTime({ resetAt, now })} 重置` };
}
