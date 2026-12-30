/**
 * 角色的姿勢：出事反應（舉手、抱頭）、閒著時的小動作（伸懶腰、喝咖啡、小跳…）與小劇場（skits.ts）的演技。
 * 不重畫角色圖：拿原本那一格做位移與擠壓，手臂、杯子、愛心這些小零件另外疊上去；
 * 手臂的膚色與袖子顏色從角色自己的圖取，使用者捏的角色也適用。
 *
 * 全部是純計算，時間由 officeState.update 餵進來；沒有姿勢的角色 `poseOf` 回 null，renderer 走原本的畫法。
 */

import {
  GESTURE_ROCK_SEC,
  POSE_COLORS,
  SKIT_STARTLE_SEC,
  VISITOR_COLORS,
} from '../../constants.js';
import type { ActKind, Character, MotionKind, SpriteData } from '../types.js';
import { CharacterState, Direction } from '../types.js';

/** 疊在角色身上的小零件；x、y 是相對角色那一格（16×32）左上角的像素。 */
export interface PoseProp {
  sprite: SpriteData;
  x: number;
  y: number;
  alpha: number;
}

export interface Pose {
  /** 整個角色的位移（像素；負的 y 是往上）。 */
  dx: number;
  dy: number;
  /** 以腳底為準的擠壓。 */
  scaleX: number;
  scaleY: number;
  /** 暫時轉頭看的方向。 */
  dir?: Direction;
  props: PoseProp[];
}

const REST: Pose = { dx: 0, dy: 0, scaleX: 1, scaleY: 1, props: [] };

// ── 誰在什麼時候擺姿勢 ──────────────────────────────────────────

const MOTION_SEC: Record<MotionKind, number> = {
  stretch: 1.8,
  yawn: 1.8,
  coffee: 3,
  lookAround: 2.4,
  hop: 0.5,
  cheer: 1,
  heart: 1.8,
  note: 1.8,
};

/** 閒著、站定、沒在跟使用者示意的 agent 才做小動作；子 agent 不做。 */
export function canPlayMotion(ch: Character): boolean {
  return (
    !ch.isSubagent &&
    !ch.isActive &&
    !ch.gesture &&
    !ch.turnFailedSec &&
    !ch.motion &&
    !ch.act &&
    !ch.usageLimit &&
    !ch.matrixEffect &&
    ch.state !== CharacterState.WALK
  );
}

/** 推進一格。等使用者的優先於抱頭；一有正事（開始工作、要示意）就停下小動作。 */
export function tickPose(
  ch: Character,
  {
    dt,
    waitingKind,
    isPoseless,
    isBedtime,
    isGestureless = false,
  }: {
    dt: number;
    waitingKind: 'question' | 'permission' | null;
    /** 什麼姿勢都不擺（省電模式）。 */
    isPoseless: boolean;
    /** 關燈了：小動作停下來，舉手照舊。 */
    isBedtime: boolean;
    /** 使用者關掉了舉手／抱頭。 */
    isGestureless?: boolean;
  },
): void {
  if (ch.glanceSec) ch.glanceSec = Math.max(0, ch.glanceSec - dt);
  if (ch.turnFailedSec) ch.turnFailedSec = ch.isActive ? 0 : Math.max(0, ch.turnFailedSec - dt);
  const gesture =
    isPoseless || isGestureless
      ? null
      : waitingKind
        ? 'raiseHand'
        : ch.turnFailedSec
          ? 'holdHead'
          : null;
  ch.gestureSec = gesture && gesture === ch.gesture ? (ch.gestureSec ?? 0) + dt : 0;
  ch.gesture = gesture;
  if (!ch.motion) return;
  const elapsedSec = ch.motion.elapsedSec + dt;
  const isOver = elapsedSec >= MOTION_SEC[ch.motion.kind];
  ch.motion =
    isOver || gesture || ch.isActive || isPoseless || isBedtime
      ? null
      : { ...ch.motion, elapsedSec };
}

// ── 零件 ────────────────────────────────────────────────────────

const FRAME_W = 16;
/** 手臂畫在比角色寬的格子上：左右各多這麼多像素（舉起來的手在頭外側）。 */
const ARM_MARGIN = 4;

type Palette = Record<string, string>;

const spriteFrom = (rows: readonly string[], palette: Palette): SpriteData =>
  rows.map((row) => [...row].map((cell) => palette[cell] ?? ''));

// 右手臂（h＝手、s＝袖子），每列 8 格，從角色的第 12 欄開始；左手臂是鏡像
const ARM_COL = 12;
// 短手臂、圓手掌；最下面三列蓋掉身側原本垂著的那隻手，舉起來才不會多出一隻
const RAISED_ARM = {
  top: 10,
  rows: [
    '...hhh..',
    '..hhhhh.',
    '..hhhhh.',
    '...hhh..',
    '...sss..',
    '...sss..',
    '..sss...',
    '..sss...',
    '.sss....',
    'sss.....',
    'ss......',
    'ss......',
    'ss......',
    'ss......',
  ],
};
const HEAD_ARM = {
  top: 7,
  rows: [
    '..hh....',
    '.hhhh...',
    '.hhhh...',
    '..hhss..',
    '....ss..',
    '....ss..',
    '....ss..',
    '....ss..',
    '....ss..',
    '...sss..',
    '...ss...',
    '..sss...',
    '.sss....',
    '.ss.....',
  ],
};

// 指著前上方（背對畫面看桌上的螢幕）與指著正前方
const POINT_UP_ARM = {
  top: 12,
  rows: [
    '.....hh.',
    '....hhh.',
    '....hh..',
    '...ss...',
    '..sss...',
    '.sss....',
    'sss.....',
    'ss......',
  ],
};
const POINT_AHEAD_ARM = { top: 19, rows: ['sssshhh.', 'sssshh..'] };

type ArmShape =
  | 'raiseOne'
  | 'raiseBoth'
  | SideArm
  | 'holdHead'
  | 'pointUpRight'
  | 'pointUpLeft'
  | 'pointRight'
  | 'pointLeft';

// 側身時的手臂（面向右；面向左是鏡像）：往前上方舉，不能套正面那兩隻
const SIDE_ARM = {
  left: 7,
  top: 8,
  rows: [
    '........hhh.',
    '.......hhhhh',
    '.......hhhhh',
    '........hhh.',
    '........ss..',
    '.......sss..',
    '.......ss...',
    '......sss...',
    '.....sss....',
    '....sss.....',
    '...sss......',
    '..sss.......',
    '.sss........',
    'sss.........',
    'ss..........',
    'ss..........',
  ],
};
// 伸懶腰時另一隻手：往上、往前錯開一點；只畫超出臉的部分，才像在身體後面
const FAR_ARM_SHIFT = { x: 1, y: -2 };
const FACE_EDGE_COL = 14;
const FAR_SLEEVE_SHADE = 0.65;

type SideArm = 'sideRaiseRight' | 'sideRaiseLeft' | 'sideStretchRight' | 'sideStretchLeft';

const SIDE_ARMS: Record<SideArm, { isLeft: boolean; hasFarArm: boolean }> = {
  sideRaiseRight: { isLeft: false, hasFarArm: false },
  sideRaiseLeft: { isLeft: true, hasFarArm: false },
  sideStretchRight: { isLeft: false, hasFarArm: true },
  sideStretchLeft: { isLeft: true, hasFarArm: true },
};

const isSideArm = (shape: ArmShape): shape is SideArm => shape in SIDE_ARMS;

const shaded = (color: string, ratio: number): string =>
  '#' +
  [1, 3, 5]
    .map((at) => Math.round(parseInt(color.slice(at, at + 2), 16) * ratio))
    .map((value) => value.toString(16).padStart(2, '0'))
    .join('');

/** 某一格（角色座標）的顏色；沒有手臂的地方是空字串。 */
function sideCell(
  { isLeft, hasFarArm }: (typeof SIDE_ARMS)[SideArm],
  { skin, sleeve }: ArmColors,
  { x, y }: { x: number; y: number },
): string {
  const facingRightX = isLeft ? FRAME_W - 1 - x : x;
  const at = (col: number, row: number) => SIDE_ARM.rows[row - SIDE_ARM.top]?.[col - SIDE_ARM.left];
  const near = at(facingRightX, y);
  if (near === 'h') return skin;
  if (near === 's') return sleeve;
  if (!hasFarArm || facingRightX < FACE_EDGE_COL) return '';
  const far = at(facingRightX - FAR_ARM_SHIFT.x, y - FAR_ARM_SHIFT.y);
  if (far === 'h') return skin;
  return far === 's' ? shaded(sleeve, FAR_SLEEVE_SHADE) : '';
}

const ARMS: Record<
  Exclude<ArmShape, SideArm>,
  { arm: { top: number; rows: readonly string[] }; side: 'right' | 'left' | 'both' }
> = {
  raiseOne: { arm: RAISED_ARM, side: 'right' },
  raiseBoth: { arm: RAISED_ARM, side: 'both' },
  holdHead: { arm: HEAD_ARM, side: 'both' },
  pointUpRight: { arm: POINT_UP_ARM, side: 'right' },
  pointUpLeft: { arm: POINT_UP_ARM, side: 'left' },
  pointRight: { arm: POINT_AHEAD_ARM, side: 'right' },
  pointLeft: { arm: POINT_AHEAD_ARM, side: 'left' },
};

export interface ArmColors {
  skin: string;
  sleeve: string;
}

const ARMS_H = 32;

/** 手臂的圖（寬 16 + 兩側 ARM_MARGIN），外面描一圈深色，跟角色圖的畫風一致。 */
export function armSprite(shape: ArmShape, colors: ArmColors): SpriteData {
  const width = FRAME_W + ARM_MARGIN * 2;
  const frontCell = (name: Exclude<ArmShape, SideArm>, x: number, y: number): string => {
    const { arm, side } = ARMS[name];
    const cellAt = (col: number): string => arm.rows[y - arm.top]?.[col - ARM_COL] ?? '.';
    const right = side === 'left' ? '.' : cellAt(x);
    const cell = right === '.' && side !== 'right' ? cellAt(FRAME_W - 1 - x) : right;
    return cell === 'h' ? colors.skin : cell === 's' ? colors.sleeve : '';
  };
  const filled = (gridX: number, y: number): string => {
    const x = gridX - ARM_MARGIN;
    return isSideArm(shape) ? sideCell(SIDE_ARMS[shape], colors, { x, y }) : frontCell(shape, x, y);
  };
  return Array.from({ length: ARMS_H }, (_, y) =>
    Array.from({ length: width }, (_, x) => {
      const own = filled(x, y);
      if (own) return own;
      const isEdge = filled(x - 1, y) || filled(x + 1, y) || filled(x, y - 1) || filled(x, y + 1);
      return isEdge ? POSE_COLORS.outline : '';
    }),
  );
}

const luminance = (color: string): number => {
  const [r, g, b] = [1, 3, 5].map((at) => parseInt(color.slice(at, at + 2), 16));
  return 0.299 * r + 0.587 * g + 0.114 * b;
};
// 描邊、瞳孔與眼白不能被當成膚色
const TOO_DARK = 70;
const TOO_BRIGHT = 245;

/** 一塊區域裡最常見的顏色（不看太暗、太亮的）；都沒有就回 null。 */
function commonColor(
  sprite: SpriteData,
  area: { left: number; right: number; top: number; bottom: number },
  minLuminance: number,
): string | null {
  const counts = new Map<string, number>();
  sprite.slice(area.top, area.bottom + 1).forEach((row) =>
    row.slice(area.left, area.right + 1).forEach((color) => {
      if (!color) return;
      const light = luminance(color);
      if (light < minLuminance || light > TOO_BRIGHT) return;
      counts.set(color, (counts.get(color) ?? 0) + 1);
    }),
  );
  return [...counts].sort((a, b) => b[1] - a[1])[0]?.[0] ?? null;
}

const FACE = { left: 5, right: 10, top: 14, bottom: 18 };
const UPPER_ARM = { left: 2, right: 4, top: 19, bottom: 21 };

const colorCache = new WeakMap<SpriteData, ArmColors>();
/** 從正面站著的那一格取膚色與袖子顏色；每張圖只算一次。 */
export function armColorsOf(front: SpriteData): ArmColors {
  const cached = colorCache.get(front);
  if (cached) return cached;
  const colors = {
    skin: commonColor(front, FACE, TOO_DARK) ?? POSE_COLORS.skin,
    // 袖子可以是深色，只排除描邊那種近乎全黑的
    sleeve: commonColor(front, UPPER_ARM, TOO_DARK / 3) ?? POSE_COLORS.sleeve,
  };
  colorCache.set(front, colors);
  return colors;
}

// 同樣顏色的手臂共用一張：縮放後的圖以物件為 key 快取（spriteCache.ts）
const armCache = new Map<string, SpriteData>();
function armProp(shape: ArmShape, colors: ArmColors, dx = 0): PoseProp {
  const key = `${shape}:${colors.skin}:${colors.sleeve}`;
  const sprite = armCache.get(key) ?? armSprite(shape, colors);
  armCache.set(key, sprite);
  return { sprite, x: dx - ARM_MARGIN, y: 0, alpha: 1 };
}

/** 側身用側面的手臂，正面與背面用原本的。 */
function armFor(
  dir: Direction,
  front: 'raiseOne' | 'raiseBoth',
  side: 'sideRaise' | 'sideStretch',
): ArmShape {
  if (dir === Direction.LEFT) return `${side}Left`;
  return dir === Direction.RIGHT ? `${side}Right` : front;
}

const { outline: o, cup: c, cupShade: d, coffee: k, steam: w } = POSE_COLORS;
const CUP_BODY = ['.oooooo..', 'okkkkkooo', 'occccdo.o', 'occccdooo', 'occccdo..', '.oooooo..'];
const CUPS: readonly SpriteData[] = [
  ['..w..w...', '...w..w..', ...CUP_BODY],
  ['...w..w..', '..w..w...', ...CUP_BODY],
].map((rows) => spriteFrom(rows, { o, c, d, k, w }));
const HEART = spriteFrom(['.r.r.', 'rlrrr', 'rrrrr', '.rrr.', '..r..'], {
  r: POSE_COLORS.heart,
  l: POSE_COLORS.heartLight,
});
const NOTE = spriteFrom(['..nnnn', '..n..n', '..n..n', '.nn.nn', '.nn.nn'], {
  n: POSE_COLORS.note,
});
const YAWN = spriteFrom(['.yy.', 'y..y', 'y..y', '.yy.'], { y: POSE_COLORS.yawn });

// ── 每個姿勢長什麼樣 ────────────────────────────────────────────

/** 0→1→0 的一次起伏。 */
const swell = (progress: number): number => Math.sin(Math.PI * Math.min(1, Math.max(0, progress)));
/** 慢慢進、停住、慢慢出（中間大半段都是 1）。 */
const hold = (progress: number): number => Math.min(1, swell(progress) * 2);

const HOP_PX = 5;
/** 起跳與落地前後這一小段壓扁。 */
const SQUASH_SHARE = 0.15;
function hopping(progress: number): Pose {
  if (progress < SQUASH_SHARE || progress > 1 - SQUASH_SHARE) {
    return { ...REST, scaleX: 1.08, scaleY: 0.92 };
  }
  const air = (progress - SQUASH_SHARE) / (1 - 2 * SQUASH_SHARE);
  return { ...REST, dy: -Math.round(swell(air) * HOP_PX) };
}

const RISE_PX = 8;
/** 從頭的右上方往上飄、最後淡掉。 */
const FADE_FROM = 0.7;
const floating = (sprite: SpriteData, progress: number): PoseProp => ({
  sprite,
  x: 13,
  y: 2 - Math.round(progress * RISE_PX),
  alpha: progress < FADE_FROM ? 1 : (1 - progress) / (1 - FADE_FROM),
});

const CUP_AT_HAND = { x: 9, y: 17 };
const CUP_AT_MOUTH = { x: 5, y: 12 };
const STEAM_SEC = 0.4;
const LOOKS = [Direction.LEFT, Direction.DOWN, Direction.RIGHT, Direction.DOWN] as const;

const MOTIONS: Record<
  MotionKind,
  (at: { progress: number; ch: Character; colors: ArmColors }) => Pose
> = {
  stretch: ({ progress, ch, colors }) => ({
    ...REST,
    scaleY: 1 + 0.06 * hold(progress),
    props:
      hold(progress) > 0.5 ? [armProp(armFor(ch.dir, 'raiseBoth', 'sideStretch'), colors)] : [],
  }),
  yawn: ({ progress }) => ({
    ...REST,
    scaleX: 1 + 0.04 * hold(progress),
    scaleY: 1 - 0.05 * hold(progress),
    props: [floating(YAWN, progress)],
  }),
  coffee: ({ progress, ch }) => {
    const elapsedSec = progress * MOTION_SEC.coffee;
    const sprite = CUPS[Math.floor(elapsedSec / STEAM_SEC) % CUPS.length];
    // 背對畫面時嘴巴看不到：杯子就拿在旁邊
    const sip = ch.dir === Direction.UP ? 0 : hold(progress * 2 - 0.5);
    const between = (from: number, to: number) => Math.round(from + (to - from) * sip);
    const x = between(CUP_AT_HAND.x, CUP_AT_MOUTH.x);
    const y = between(CUP_AT_HAND.y, CUP_AT_MOUTH.y);
    return { ...REST, props: [{ sprite, x, y, alpha: 1 }] };
  },
  lookAround: ({ progress, ch }) => {
    const dir = LOOKS[Math.min(LOOKS.length - 1, Math.floor(progress * LOOKS.length))];
    if (ch.state !== CharacterState.TYPE) return { ...REST, dir };
    // 坐著不能整個人轉過去：左右探一下
    return { ...REST, dx: dir === Direction.LEFT ? -1 : dir === Direction.RIGHT ? 1 : 0 };
  },
  hop: ({ progress }) => hopping(progress),
  cheer: ({ progress }) => hopping((progress * 2) % 1),
  heart: ({ progress }) => ({ ...REST, props: [floating(HEART, progress)] }),
  note: ({ progress }) => ({
    ...REST,
    dx: Math.floor(progress * 6) % 2,
    props: [floating(NOTE, progress)],
  }),
};

// ── 小劇場 ──────────────────────────────────────────────────────

/** 偷看時頭上的眼睛（使用者挑的圖，外面一格深色描邊）。 */
export const PEEK_EYES = spriteFrom(
  [
    '..OOO..OOO..',
    '.OWWWOOWWWO.',
    'OWWWWWWWWWWO',
    'OWWOOWWWOOWO',
    'OWWOOWWWOOWO',
    'OWWWWWWWWWWO',
    '.OWWWOOWWWO.',
    '..OOO..OOO..',
  ],
  { O: POSE_COLORS.eyeOutline, W: POSE_COLORS.eyeWhite },
);
const BULB = spriteFrom(
  ['..ooo..', '.oyyyo.', 'oylyyyo', 'oyyyyyo', '.oyyyo.', '..obo..', '..obo..', '...o...'],
  {
    o: POSE_COLORS.eyeOutline,
    y: POSE_COLORS.bulb,
    l: POSE_COLORS.bulbLight,
    b: POSE_COLORS.bulbBase,
  },
);
const ALARM = spriteFrom(['oooo', 'orro', 'orro', 'orro', 'oooo', 'orro', 'oooo'], {
  o: POSE_COLORS.eyeOutline,
  r: POSE_COLORS.alarm,
});
const SWEAT = spriteFrom(['..o..', '.oso.', 'oslso', 'ossso', '.ooo.'], {
  o: POSE_COLORS.eyeOutline,
  s: POSE_COLORS.sweat,
  l: POSE_COLORS.sweatLight,
});

const PUDDING = spriteFrom(
  [
    '....kkkk....',
    '...kcccck...',
    '..kcccccck..',
    '..kycycyyk..',
    '.kyyyyyyyyk.',
    '.kyeyyyyeyk.',
    '.kryyeeyyrk.',
    'kkyyyyyyyykk',
    'kwwwwwwwwwwk',
    '.kkkkkkkkkk.',
  ],
  VISITOR_COLORS.pudding,
);
/** 暈的時候在頭上繞的星星。 */
const STAR = spriteFrom(['.y.', 'yyy', '.y.'], { y: POSE_COLORS.bulb });
const STAR_ORBIT = { x: 7, y: 3, rx: 7, ry: 2, turnsPerSec: 1.2, count: 3 };
function circlingStars(elapsedSec: number): PoseProp[] {
  const { x, y, rx, ry, turnsPerSec, count } = STAR_ORBIT;
  return Array.from({ length: count }, (_, index) => {
    const angle = 2 * Math.PI * (elapsedSec * turnsPerSec + index / count);
    return {
      sprite: STAR,
      x: x + Math.round(Math.cos(angle) * rx),
      y: y + Math.round(Math.sin(angle) * ry),
      alpha: 1,
    };
  });
}

/** 每 `everySec` 秒換一次的 0／1。 */
const beat = (elapsedSec: number, everySec: number): number =>
  Math.floor(elapsedSec / everySec) % 2;

const JAB_SEC = 0.3;
const KICK_SEC = 0.18;
const NOD_SEC = 0.35;
const TIPTOE_SEC = 0.28;
const SWAY_SEC = 0.9;
const FLOAT_SEC = 1.8;
const POP_SEC = 0.25;
const PLOP_SEC = 0.15;

function pointingArm(ch: Character, isLeft: boolean): { shape: ArmShape; dx: number } {
  if (ch.dir === Direction.UP) return { shape: isLeft ? 'pointUpLeft' : 'pointUpRight', dx: 0 };
  // 側面的身體比較窄：手臂往身體靠，才不會浮在旁邊
  if (ch.dir === Direction.LEFT) return { shape: 'pointLeft', dx: 3 };
  if (ch.dir === Direction.RIGHT) return { shape: 'pointRight', dx: -3 };
  return { shape: isLeft ? 'pointLeft' : 'pointRight', dx: 0 };
}

type ActPose = (at: {
  elapsedSec: number;
  isPointingLeft: boolean;
  ch: Character;
  colors: ArmColors;
}) => Pose;

/** 沒列的（走去集合）就是平常走路的樣子。 */
const ACTS: Partial<Record<ActKind, ActPose>> = {
  point: ({ elapsedSec, isPointingLeft, ch, colors }) => {
    const { shape, dx } = pointingArm(ch, isPointingLeft);
    const jab = beat(elapsedSec, JAB_SEC) * (shape.endsWith('Left') ? -1 : 1);
    const idea = elapsedSec < FLOAT_SEC ? [floating(BULB, elapsedSec / FLOAT_SEC)] : [];
    return { ...REST, props: [armProp(shape, colors, dx + jab), ...idea] };
  },
  // 拎在半空中：身體拉長、左右晃
  held: ({ elapsedSec }) => ({
    ...REST,
    dx: beat(elapsedSec, KICK_SEC) ? 1 : -1,
    scaleX: 0.94,
    scaleY: 1.08,
  }),
  dizzy: ({ elapsedSec }) => ({
    ...REST,
    dx: beat(elapsedSec, NOD_SEC) ? 1 : -1,
    props: circlingStars(elapsedSec),
  }),
  eat: ({ elapsedSec }) => ({
    ...REST,
    scaleY: beat(elapsedSec, NOD_SEC) ? 0.96 : 1,
    props: [
      { sprite: PUDDING, x: 2, y: 19, alpha: 1 },
      ...(elapsedSec > FLOAT_SEC
        ? [floating(HEART, ((elapsedSec - FLOAT_SEC) % FLOAT_SEC) / FLOAT_SEC)]
        : []),
    ],
  }),
  nod: ({ elapsedSec }) => ({ ...REST, scaleY: beat(elapsedSec, NOD_SEC) ? 0.95 : 1 }),
  startle: ({ elapsedSec }) => ({
    ...hopping(Math.min(1, elapsedSec / SKIT_STARTLE_SEC)),
    props: [{ sprite: ALARM, x: 6, y: -3, alpha: 1 }],
  }),
  dash: () => ({ ...REST, scaleX: 1.08, scaleY: 0.94 }),
  innocent: ({ elapsedSec }) => ({
    ...REST,
    // 一屁股坐下
    scaleX: elapsedSec < PLOP_SEC ? 1.1 : 1,
    scaleY: elapsedSec < PLOP_SEC ? 0.88 : 1,
    props: [{ sprite: SWEAT, x: 13, y: 5 + Math.min(4, Math.floor(elapsedSec * 3)), alpha: 1 }],
  }),
  sneak: ({ elapsedSec }) => ({ ...REST, scaleY: 0.92, dy: -beat(elapsedSec, TIPTOE_SEC) }),
  peek: ({ elapsedSec }) => {
    const pop = Math.min(1, elapsedSec / POP_SEC);
    const sway = beat(elapsedSec, SWAY_SEC);
    return {
      ...REST,
      // 左右探頭，墊著腳
      dx: sway ? 2 : -2,
      scaleY: 1 + 0.05 * pop,
      props: [{ sprite: PEEK_EYES, x: 2, y: -1 - Math.round(pop * 3) + sway, alpha: pop }],
    };
  },
  slink: ({ elapsedSec }) => ({
    ...REST,
    props: [floating(NOTE, (elapsedSec % FLOAT_SEC) / FLOAT_SEC)],
  }),
};

/** 這一格的姿勢；沒有就是 null。`front` 是正面站著的那一格（取膚色用）。 */
export function poseOf(ch: Character, front: SpriteData): Pose | null {
  if (ch.gesture) {
    const rock = Math.floor((ch.gestureSec ?? 0) / GESTURE_ROCK_SEC) % 2;
    const colors = armColorsOf(front);
    return ch.gesture === 'raiseHand'
      ? { ...REST, props: [armProp(armFor(ch.dir, 'raiseOne', 'sideRaise'), colors, rock)] }
      : { ...REST, dx: rock, props: [armProp('holdHead', colors)] };
  }
  if (ch.act) {
    const { kind, elapsedSec, isPointingLeft } = ch.act;
    return ACTS[kind]?.({ elapsedSec, isPointingLeft, ch, colors: armColorsOf(front) }) ?? null;
  }
  if (!ch.motion) return ch.glanceSec ? { ...REST, dir: ch.glanceDir ?? Direction.DOWN } : null;
  const progress = ch.motion.elapsedSec / MOTION_SEC[ch.motion.kind];
  return MOTIONS[ch.motion.kind]({ progress, ch, colors: armColorsOf(front) });
}
