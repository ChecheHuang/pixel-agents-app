import type { UsageLimits } from '../../../core/src/messages.js';
import { usagePanelView } from './usagePanelView.js';

/** The two windows, in `/usage`'s order and words (the short title is for a
 *  narrow window, index.css `.usage-panel`). */
const PERIODS = [
  { key: 'fiveHour', label: '目前工作階段', shortLabel: '工作階段' },
  { key: 'sevenDay', label: '本週（所有模型）', shortLabel: '本週' },
] as const;

/**
 * Desktop usage, laid out like Claude Code's `/usage`: per window a title,
 * a bar with the share used beside it, and the clock time it resets, the two
 * windows side by side. Always on show; the phone keeps the compact bars.
 */
export function UsagePanel({ limits, now }: { limits: UsageLimits | undefined; now: number }) {
  const at = new Date(now);
  return (
    <div className="usage-panel" data-testid="usage-panel">
      {PERIODS.map(({ key, label, shortLabel }) => {
        const view = usagePanelView({ window: limits?.[key], now: at });
        return (
          <div key={key} className="usage-panel-item" data-period={key}>
            <span className="usage-panel-title">
              <span className="usage-panel-full">{label}</span>
              <span className="usage-panel-short">{shortLabel}</span>
            </span>
            <div className="usage-panel-track">
              <div className="usage-panel-fill" style={{ width: `${view.used ?? 0}%` }} />
            </div>
            <span className="usage-panel-used">{view.usedText}</span>
            <span className="usage-panel-reset">{view.reset}</span>
          </div>
        );
      })}
    </div>
  );
}
