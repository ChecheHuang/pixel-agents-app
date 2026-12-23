/**
 * What the usage bars show, from the last `usageLimits` the server sent. Pure
 * (no DOM, no clock of its own), so the rules are Node-tested.
 *
 * Reports only arrive while a Claude Code session is open, so the numbers can
 * be old. Two things stay true anyway: a window past its reset time has reset
 * (full bar, whatever was last reported), and the age of the numbers is shown.
 */

import type { UsageWindow } from '../../../core/src/messages.js';
import {
  USAGE_BAR_LOW_FRACTION,
  USAGE_BAR_WARN_FRACTION,
  USAGE_HEART_MAX_BPM,
} from '../constants.js';

/** How full a bar reads, which colour band it is in, and what it says. */
export interface UsageBarView {
  /** Share of the window LEFT, 0-1. Null when nothing is known. */
  remaining: number | null;
  level: 'ok' | 'warn' | 'low' | 'unknown';
  /** Shown beside the bar: "73%", or "--" when nothing is known. */
  percent: string;
  /** Shown on hover: "resets in 2h 14m", or why there is no time. */
  reset: string;
}

/** One bar's view of a window at `nowMs`. */
export function usageBarView(window: UsageWindow | undefined, nowMs: number): UsageBarView {
  if (!window) return { remaining: null, level: 'unknown', percent: '--', reset: 'no data yet' };
  const resetAtMs = window.resetsAt * 1000;
  if (resetAtMs <= nowMs) {
    return { remaining: 1, level: 'ok', percent: '100%', reset: 'reset since the last report' };
  }
  const remaining = Math.min(1, Math.max(0, (100 - window.usedPercentage) / 100));
  const level =
    remaining <= USAGE_BAR_LOW_FRACTION
      ? 'low'
      : remaining <= USAGE_BAR_WARN_FRACTION
        ? 'warn'
        : 'ok';
  return {
    remaining,
    level,
    percent: `${Math.round(remaining * 100)}%`,
    reset: `resets in ${formatDuration(resetAtMs - nowMs)}`,
  };
}

/** Seconds per heartbeat for a share left: the pace is proportional to it
 *  (a full plan beats at USAGE_HEART_MAX_BPM), and an empty or unknown plan
 *  has no beat at all (null). */
export function heartBeatPeriodSec(remaining: number | null): number | null {
  if (remaining === null || remaining <= 0) return null;
  return 60 / (USAGE_HEART_MAX_BPM * remaining);
}

/** "3d 4h", "2h 14m", "9m", "<1m" — the two largest units. */
export function formatDuration(ms: number): string {
  const minutes = Math.floor(ms / 60_000);
  if (minutes < 1) return '<1m';
  const days = Math.floor(minutes / 1440);
  const hours = Math.floor((minutes % 1440) / 60);
  const mins = minutes % 60;
  if (days > 0) return hours > 0 ? `${days}d ${hours}h` : `${days}d`;
  if (hours > 0) return mins > 0 ? `${hours}h ${mins}m` : `${hours}h`;
  return `${mins}m`;
}

const DURATION_UNIT_WORDS: Record<string, string> = { d: '天', h: '小時', m: '分' };

/** formatDuration in words: "2 天 3 小時", "5 小時 12 分鐘", "不到 1 分鐘". */
function durationWords(ms: number): string {
  const short = formatDuration(ms);
  if (short === '<1m') return '不到 1 分鐘';
  return short
    .replace(/(\d+)([dhm])/g, (_, n: string, unit: string) => `${n} ${DURATION_UNIT_WORDS[unit]}`)
    .replace(/分$/, '分鐘');
}

/** "剛剛更新" / "12 分鐘前更新", or the hint for no report at all
 *  (`providerName`: whose sessions report it). */
export function freshnessLabel(
  updatedAtMs: number | undefined,
  nowMs: number,
  providerName: string,
): string {
  if (updatedAtMs === undefined) return `${providerName} 的對話有回覆後就會更新`;
  const age = nowMs - updatedAtMs;
  return age < 60_000 ? '剛剛更新' : `${durationWords(age)}前更新`;
}
