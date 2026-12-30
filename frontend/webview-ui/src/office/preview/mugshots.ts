import {
  MUGSHOT_CROP_LEFT_COL,
  MUGSHOT_CROP_SIDE_PX,
  MUGSHOT_CROP_TOP_ROW,
  MUGSHOT_RENDER_ZOOM,
} from '../../constants.js';
import { getCachedSprite } from '../sprites/spriteCache.js';
import { getCharacterSprites, getLoadedCharacterCount } from '../sprites/spriteData.js';
import { Direction } from '../types.js';

/** 每個角色的大頭照（索引就是 palette），給工坊的「開 agent」選單挑人用。 */
export function characterMugshots(): HTMLCanvasElement[] {
  const zoom = MUGSHOT_RENDER_ZOOM;
  const side = MUGSHOT_CROP_SIDE_PX * zoom;
  return Array.from({ length: getLoadedCharacterCount() }, (_, palette) => {
    const canvas = document.createElement('canvas');
    canvas.width = side;
    canvas.height = side;
    const ctx = canvas.getContext('2d')!;
    ctx.imageSmoothingEnabled = false;
    const front = getCharacterSprites(palette, 0).walk[Direction.DOWN][0];
    const left = MUGSHOT_CROP_LEFT_COL * zoom;
    const top = MUGSHOT_CROP_TOP_ROW * zoom;
    ctx.drawImage(getCachedSprite(front, zoom), left, top, side, side, 0, 0, side, side);
    return canvas;
  });
}
