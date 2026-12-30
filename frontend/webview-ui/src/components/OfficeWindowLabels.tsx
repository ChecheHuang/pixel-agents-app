/**
 * 辦公室小窗上的字：頭上的泡泡、腳下的名字、滑過或選到時正在做什麼，跟主畫面看到的一樣。
 * 位置用百分比，小窗怎麼縮放都對得上；資料由小窗每次重畫時算好（內容沒變不重新 render）。
 */
import {
  BUBBLE_VERTICAL_OFFSET_PX,
  DONE_CHECK,
  DONE_GREEN,
  DONE_INK,
  NAME_TAG_OFFSET_PX,
} from '../constants.js';
import type { WindowLabel } from './officeWindowLabelData.js';

/** 泡泡圖是工坊的 agent-status.js 畫的（內容固定，只吃兩種代號） */
type BubbleHost = Window & {
  __pixelAgentsApp?: { bubbleSvg?: (kind: 'question' | 'permission') => string };
};

/** 大勾泡泡的寬度（世界座標，一格 16） */
const DONE_WIDTH = 9;

/** 上下跳一格，跟「!」「?」的泡泡一樣（keyframes 在 agent-status.js） */
function DoneBubble() {
  return (
    <svg
      viewBox="0 0 17 19"
      className="block w-full [animation:pa-status-bob_0.9s_step-end_infinite]"
      style={{ '--pa-px': '2px' } as React.CSSProperties}
      shapeRendering="crispEdges"
      aria-hidden="true"
    >
      <path
        d="M5 0h7v1h2v1h1v1h1v2h1v6h-1v2h-1v1h-1v1h-2v1h-1v2h-1v1h-2v-1h-1v-2h-1v-1h-2v-1h-1v-1h-1v-2h-1v-6h1v-2h1v-1h1v-1h2z"
        fill={DONE_INK}
      />
      <path
        d="M5 1h7v1h2v1h1v2h1v6h-1v2h-1v1h-2v1h-2v2h-1v1h-1v-2h-1v-2h-2v-1h-2v-2h-1v-6h1v-2h1v-1h2z"
        fill={DONE_GREEN}
      />
      <path d="M11 5h2v2h-2v2H9v2H7v1H6v-1H5v-1H4V8h2v1h1v1h1V9h1V8h1V7h1z" fill={DONE_CHECK} />
    </svg>
  );
}

export function OfficeWindowLabels({
  labels,
  area,
}: {
  labels: WindowLabel[];
  area: { width: number; height: number };
}) {
  // 角色腳下往下、往上各偏多少（世界座標換成百分比）
  const percent = (offset: number) => (offset / area.height) * 100;
  return (
    <div className="absolute inset-0 overflow-hidden pointer-events-none z-10">
      {labels.map(({ id, x, y, tag, isExternal, bubble, activity }) => (
        <div key={id}>
          {activity && (
            <div
              className="absolute flex flex-col items-center -translate-x-1/2 -translate-y-full text-xs leading-tight whitespace-nowrap"
              style={{ left: `${x}%`, top: `${y - percent(BUBBLE_VERTICAL_OFFSET_PX)}%` }}
            >
              {activity && <span className="bg-bg border border-border px-2">{activity}</span>}
            </div>
          )}
          {(bubble === 'question' || bubble === 'permission') && (
            // 大小跟著畫面縮放：11×12 是圖本身的格數
            <div
              className="absolute -translate-x-1/2 -translate-y-full"
              style={{
                left: `${x}%`,
                top: `${y - percent(BUBBLE_VERTICAL_OFFSET_PX)}%`,
                width: `${(11 / area.width) * 100}%`,
                aspectRatio: '11 / 12',
              }}
              data-bubble={bubble}
              dangerouslySetInnerHTML={{
                __html: (window as BubbleHost).__pixelAgentsApp?.bubbleSvg?.(bubble) ?? '',
              }}
            />
          )}
          {bubble === 'done' && (
            // 放在頭的右邊：放頭頂會蓋住後面那位的名牌
            <div
              className="absolute"
              style={{
                left: `${x + (5 / area.width) * 100}%`,
                top: `${y - percent(BUBBLE_VERTICAL_OFFSET_PX - 6)}%`,
                width: `${(DONE_WIDTH / area.width) * 100}%`,
                pointerEvents: 'auto',
                cursor: 'pointer',
              }}
              data-agent-id={id}
              data-bubble="done"
              title="做完了，點我看看"
            >
              <DoneBubble />
            </div>
          )}
          {(tag || bubble === 'done') && (
            <div
              className="agent-name-tag"
              data-external={isExternal ? 'true' : 'false'}
              data-agent-id={id}
              style={{
                left: `${x}%`,
                top: `${y + percent(NAME_TAG_OFFSET_PX)}%`,
                pointerEvents: 'auto',
                cursor: 'pointer',
                // 做完了：整塊名牌變綠
                ...(bubble === 'done' && {
                  color: DONE_INK,
                  background: DONE_GREEN,
                  border: `1px solid ${DONE_INK}`,
                }),
              }}
            >
              {tag ?? '好了！'}
            </div>
          )}
        </div>
      ))}
    </div>
  );
}
