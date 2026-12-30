import type { HandsPose } from '../../typing/typingHands.js';
import type { SpriteData } from '../types.js';

/** 貓掌：米白掌心配粉紅肉球，縮到很小還是認得出是手。 */
const COLORS: Readonly<Record<string, string>> = {
  '.': '',
  O: '#2a2438',
  W: '#fff6e8',
  P: '#f48fa6',
  K: '#3a3f55',
  k: '#aeb6cf',
};

/** 跟大頭照一樣寬（MUGSHOT_CROP_SIDE_PX）。 */
const KEYBOARD = [
  '.KKKKKKKKKKKKKKKKKK.',
  'KkKkKkKkKkKkKkKkKkKK',
  'KKkKkKkKkKkKkKkKkKkK',
  'KKKKKKKKKKKKKKKKKKKK',
];
const HAND = ['..OOOO..', '.OWWWWO.', 'OWPWWPWO', 'OWWPPWWO', 'OWPPPPWO', '.OOOOOO.'];

const LEFT_HAND_COL = 1;
const RIGHT_HAND_COL = 11;
const HAND_UP_ROW = 0;
const HAND_DOWN_ROW = 3;
const KEYBOARD_ROW = 7;

/** 把一塊圖疊到底圖上（透明的點不蓋），回傳新的圖。 */
function overlay({
  base,
  piece,
  row,
  col,
}: {
  base: readonly string[];
  piece: readonly string[];
  row: number;
  col: number;
}): string[] {
  return base.map((line, r) =>
    [...line]
      .map((dot, c) => {
        const top = piece[r - row]?.[c - col] ?? '.';
        return top === '.' ? dot : top;
      })
      .join(''),
  );
}

function handsSprite({ leftRow, rightRow }: { leftRow: number; rightRow: number }): SpriteData {
  const blank = '.'.repeat(KEYBOARD[0].length);
  const desk = [...Array.from({ length: KEYBOARD_ROW }, () => blank), ...KEYBOARD];
  const withLeft = overlay({ base: desk, piece: HAND, row: leftRow, col: LEFT_HAND_COL });
  const withBoth = overlay({ base: withLeft, piece: HAND, row: rightRow, col: RIGHT_HAND_COL });
  return withBoth.map((line) => [...line].map((dot) => COLORS[dot]));
}

export const TYPING_HANDS_SPRITES: Readonly<Record<Exclude<HandsPose, 'hidden'>, SpriteData>> = {
  rest: handsSprite({ leftRow: HAND_DOWN_ROW, rightRow: HAND_DOWN_ROW }),
  left: handsSprite({ leftRow: HAND_DOWN_ROW, rightRow: HAND_UP_ROW }),
  right: handsSprite({ leftRow: HAND_UP_ROW, rightRow: HAND_DOWN_ROW }),
};
