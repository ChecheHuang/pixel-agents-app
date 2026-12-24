import type { CSSProperties } from 'react';
import { memo } from 'react';

import { PIXEL_ICON_SCALE } from '../../constants.js';
import { useDevicePixelRatio } from '../../hooks/useDevicePixelRatio.js';
import { gridRuns } from './pixelGrid.js';
import type { PixelIconName } from './pixelIcons.js';
import { ICONS } from './pixelIcons.js';
import { devicePixelsPerArtPixel } from './pixelSnap.js';
import { PixelSvg } from './PixelSvg.js';

export type { PixelIconName } from './pixelIcons.js';

/**
 * A pixel-art icon in the text colour. Each icon pixel covers a whole number
 * of device pixels (`scale` CSS px, rounded down when the display or browser
 * zoom makes that fractional), so its rows and columns all come out equal
 * (pixelSnap.ts).
 *
 * memo：圖示到處都是（側欄每個資料夾就有一兩個），外層重畫時，沒變的圖示不必重算格子、重比每個 rect。
 */
export const PixelIcon = memo(function PixelIcon({
  name,
  scale = PIXEL_ICON_SCALE,
  className = '',
  style,
}: {
  name: PixelIconName;
  /** CSS pixels per icon pixel. Whole numbers only: 1 is one step smaller. */
  scale?: number;
  className?: string;
  /** Whole-pixel transforms only (a nudge), so the icon stays crisp. */
  style?: CSSProperties;
}) {
  const grid = ICONS[name];
  const cols = Math.max(...grid.map((row) => row.length));
  const dpr = useDevicePixelRatio();
  const unit = devicePixelsPerArtPixel(scale, dpr) / dpr;

  return (
    <PixelSvg
      rects={gridRuns(grid)}
      width={cols}
      height={grid.length}
      unit={unit}
      className={className}
      style={style}
    />
  );
});
