/**
 * 辦公室小劇場：兩個閒著的角色湊到同一張桌子「裝忙」，或一個躡手躡腳走到正在忙的人背後「偷看」。
 *
 * 誰能演、站哪裡、演到哪一步都在這裡；什麼時候開演由工坊的 src/office-fun.js 決定（隔好幾分鐘一次）。
 * 演的人這段時間不走平常的閒晃（officeState.update 改叫 characters.ts 的 updateActor），長相在 characterPoses.ts。
 * 一有正事（開始工作、舉手、抱頭、使用者叫它走去別處）就當場放人，不擋任何人的路。
 */

import {
  GLANCE_SEC,
  SKIT_BUSY_SEC,
  SKIT_GATHER_MAX_SEC,
  SKIT_INNOCENT_SEC,
  SKIT_PEEK_SEC,
  SKIT_STARTLE_SEC,
  SKIT_TAKE_TURNS_SEC,
  SNACK_MAX_MEMBERS,
  SNACK_SEC,
} from '../../constants.js';
import { findPath, isWalkable } from '../layout/tileMap.js';
import type { ActKind, Character, Seat, TileType } from '../types.js';
import { CharacterState, Direction, TILE_SIZE } from '../types.js';
import { canPlayMotion } from './characterPoses.js';
import { restInChair } from './characters.js';

export type SkitKind = 'busy' | 'peek' | 'snack';

type Tile = { col: number; row: number };

/** 演出用得到的辦公室現況。 */
export interface SkitStage {
  characters: ReadonlyMap<number, Character>;
  seats: ReadonlyMap<string, Seat>;
  /** 有電腦的座位（workstations.ts）。 */
  seatWorkstations: ReadonlyMap<string, string>;
  walkableTiles: readonly Tile[];
  tileMap: TileType[][];
  blockedTiles: ReadonlySet<string>;
  /** 這個角色在等使用者嗎（問問題、等核准）。 */
  isWaiting: (ch: Character) => boolean;
  /** 0～1 的亂數。 */
  roll: () => number;
}

interface Member {
  id: number;
  /** 這場戲給它的路線（同一個陣列）；角色身上的換掉了，就是別人叫它去別處。 */
  path: Tile[];
}

/** gather：走向定點；perform：正在演；startle：被發現嚇一跳；leave：散場。 */
type SkitPhase = 'gather' | 'perform' | 'startle' | 'leave';

export interface Skit {
  kind: SkitKind;
  phase: SkitPhase;
  /** 這一段演了多久。 */
  elapsedSec: number;
  /** 戲在誰的座位旁邊演：裝忙是坐著的那位，偷看是被偷看的那位（它不算演員）。 */
  hostId: number;
  members: readonly Member[];
}

const keyOf = ({ col, row }: Tile): string => `${col},${row}`;
const seatTile = (seat: Seat): Tile => ({ col: seat.seatCol, row: seat.seatRow });
const isSameTile = (a: Tile, b: Tile): boolean => a.col === b.col && a.row === b.row;
const tileOf = (ch: Character): Tile => ({ col: ch.tileCol, row: ch.tileRow });

// ── 站哪裡 ──────────────────────────────────────────────────────

const AHEAD: Record<Direction, Tile> = {
  [Direction.DOWN]: { col: 0, row: 1 },
  [Direction.LEFT]: { col: -1, row: 0 },
  [Direction.RIGHT]: { col: 1, row: 0 },
  [Direction.UP]: { col: 0, row: -1 },
};

/** 座位旁邊的一格：ahead 是往面對的方向幾格，side 是往旁邊幾格。 */
function tileBy(seat: Seat, { ahead, side }: { ahead: number; side: number }): Tile {
  const { col, row } = AHEAD[seat.facingDir];
  return {
    col: seat.seatCol + col * ahead - row * side,
    row: seat.seatRow + row * ahead + col * side,
  };
}

const BEHIND = [
  { ahead: -1, side: 0 },
  { ahead: -1, side: 1 },
  { ahead: -1, side: -1 },
];
const BESIDE = [
  { ahead: 0, side: 1 },
  { ahead: 0, side: -1 },
  { ahead: -1, side: 1 },
  { ahead: -1, side: -1 },
];

/** 一起看螢幕站哪裡，最適合的在前面：先左右兩側，再來是斜後方。 */
export const spotsBeside = (seat: Seat): Tile[] => BESIDE.map((offset) => tileBy(seat, offset));
/** 偷看站哪裡：先正後方，再來是斜後方。 */
export const spotsBehind = (seat: Seat): Tile[] => BEHIND.map((offset) => tileBy(seat, offset));

/** 別人站著或正要走去的格子。 */
function takenByOthers(stage: SkitStage, id: number): Set<string> {
  const others = [...stage.characters.values()].filter((ch) => ch.id !== id);
  return new Set(
    others.flatMap((ch) => [tileOf(ch), ...ch.path.slice(-1)].map((tile) => keyOf(tile))),
  );
}

const ownSeat = (stage: SkitStage, ch: Character): Seat | undefined =>
  ch.seatId ? stage.seats.get(ch.seatId) : undefined;

/** 走到 `to` 的路線；已經在那裡是 []，走不到是 null。走到一半的那一步先走完，人才不會跳回上一格。 */
function routeTo({ stage, ch, to }: { stage: SkitStage; ch: Character; to: Tile }): Tile[] | null {
  const step = ch.moveProgress > 0 ? ch.path.slice(0, 1) : [];
  const from = step[0] ?? tileOf(ch);
  if (isSameTile(from, to)) return step;
  const seat = ownSeat(stage, ch);
  const blocked = new Set(stage.blockedTiles);
  if (seat) blocked.delete(keyOf(seatTile(seat)));
  const rest = findPath(from.col, from.row, to.col, to.row, stage.tileMap, blocked);
  return rest.length > 0 ? [...step, ...rest] : null;
}

// ── 選角 ────────────────────────────────────────────────────────

/** 閒著、站定、頭上沒東西、沒在等使用者的才上場。 */
const canAct = (stage: SkitStage, ch: Character): boolean =>
  canPlayMotion(ch) && !ch.bubbleType && !stage.isWaiting(ch);

/** 正坐在自己位子上忙的人才值得偷看。 */
export function isBusyAtDesk(stage: SkitStage, ch: Character | undefined): boolean {
  if (!ch?.isActive || ch.isSubagent || ch.matrixEffect || ch.gesture || ch.usageLimit)
    return false;
  const seat = ownSeat(stage, ch);
  return (
    seat !== undefined &&
    ch.state === CharacterState.TYPE &&
    isSameTile(tileOf(ch), seatTile(seat)) &&
    !stage.isWaiting(ch)
  );
}

/** 從隨機的一個開始輪，每次不會都是同一個人先。 */
function fromRandom<T>(items: readonly T[], roll: number): T[] {
  const start = Math.min(items.length - 1, Math.floor(roll * items.length));
  return [...items.slice(start), ...items.slice(0, Math.max(0, start))];
}

interface Visit {
  ch: Character;
  path: Tile[];
}

/** 走去這幾個位置之一最近的那個人；前面的位置優先，都走不到就是 null。 */
function closestVisit(
  stage: SkitStage,
  { visitors, spots }: { visitors: readonly Character[]; spots: readonly Tile[] },
): Visit | null {
  const blocked = new Set(stage.blockedTiles);
  const open = spots.filter(({ col, row }) => isWalkable(col, row, stage.tileMap, blocked));
  const visitsTo = (to: Tile): Visit[] =>
    visitors.flatMap((ch) => {
      if (takenByOthers(stage, ch.id).has(keyOf(to))) return [];
      const path = routeTo({ stage, ch, to });
      return path ? [{ ch, path }] : [];
    });
  for (const spot of open) {
    const [closest] = visitsTo(spot).sort((a, b) => a.path.length - b.path.length);
    if (closest) return closest;
  }
  return null;
}

function act(ch: Character, kind: ActKind, isPointingLeft = false): void {
  if (ch.act?.kind === kind) return;
  ch.act = { kind, elapsedSec: 0, isPointingLeft };
}

/** 照路線出發；回傳記著這條路線的演員。 */
function setOff({ ch, path }: Visit, kind: ActKind): Member {
  ch.motion = null;
  ch.path = path;
  if (path.length > 0 && ch.state !== CharacterState.WALK) {
    ch.state = CharacterState.WALK;
    ch.moveProgress = 0;
    ch.frame = 0;
    ch.frameTimer = 0;
  }
  act(ch, kind);
  return { id: ch.id, path };
}

function castBusy(stage: SkitStage): Skit | null {
  const idle = [...stage.characters.values()].filter((ch) => canAct(stage, ch));
  if (idle.length < 2) return null;
  for (const host of fromRandom(idle, stage.roll())) {
    const seat = ownSeat(stage, host);
    if (!seat || !stage.seatWorkstations.has(seat.uid)) continue;
    const path = routeTo({ stage, ch: host, to: seatTile(seat) });
    if (!path) continue;
    const visitors = idle.filter((ch) => ch !== host);
    const guest = closestVisit(stage, { visitors, spots: spotsBeside(seat) });
    if (!guest) continue;
    const members = [setOff({ ch: host, path }, 'gather'), setOff(guest, 'gather')];
    return { kind: 'busy', phase: 'gather', elapsedSec: 0, hostId: host.id, members };
  }
  return null;
}

function castPeek(stage: SkitStage): Skit | null {
  const everyone = [...stage.characters.values()];
  const visitors = everyone.filter((ch) => canAct(stage, ch));
  if (visitors.length === 0) return null;
  const busy = everyone.filter((ch) => isBusyAtDesk(stage, ch));
  for (const target of fromRandom(busy, stage.roll())) {
    const visit = closestVisit(stage, { visitors, spots: spotsBehind(ownSeat(stage, target)!) });
    if (!visit) continue;
    const members = [setOff(visit, 'sneak')];
    return { kind: 'peek', phase: 'gather', elapsedSec: 0, hostId: target.id, members };
  }
  return null;
}

// 隔開站：角色和格子一樣寬，站相鄰的格子會疊成一團
const AROUND = [
  { col: 0, row: 0 },
  { col: 2, row: 0 },
  { col: -2, row: 0 },
  { col: 4, row: 0 },
  { col: 1, row: 2 },
  { col: -1, row: 2 },
];

/** 走去這塊空地的人，一格一位。 */
function gatherAround(stage: SkitStage, center: Tile, idle: readonly Character[]): Visit[] {
  return AROUND.reduce<Visit[]>((found, offset) => {
    if (found.length >= SNACK_MAX_MEMBERS) return found;
    const spot = { col: center.col + offset.col, row: center.row + offset.row };
    const visitors = idle.filter((ch) => !found.some((visit) => visit.ch === ch));
    const visit = closestVisit(stage, { visitors, spots: [spot] });
    return visit ? [...found, visit] : found;
  }, []);
}

/**
 * 下午點心：閒著的人聚到同一塊空地。先找站得下所有人的地方，找不到再將就兩個人
 * （只有一位閒著就自己吃）。
 */
function castSnack(stage: SkitStage): Skit | null {
  const idle = [...stage.characters.values()].filter((ch) => canAct(stage, ch));
  if (idle.length === 0) return null;
  const centers = fromRandom(stage.walkableTiles, stage.roll());
  for (const need of [Math.min(SNACK_MAX_MEMBERS, idle.length), Math.min(2, idle.length)]) {
    for (const center of centers) {
      const visits = gatherAround(stage, center, idle);
      if (visits.length < need) continue;
      const members = visits.map((visit) => setOff(visit, 'gather'));
      return { kind: 'snack', phase: 'gather', elapsedSec: 0, hostId: members[0].id, members };
    }
  }
  return null;
}

/** 開演：挑人、出發；湊不齊人或沒地方站就回 null，什麼都不動。 */
export const castSkit = (kind: SkitKind, stage: SkitStage): Skit | null =>
  ({ busy: castBusy, peek: castPeek, snack: castSnack })[kind](stage);

// ── 演 ──────────────────────────────────────────────────────────

/** 停在這一格；是自己的位子就坐下，不是就站著，轉向 `dir`。 */
function stand(stage: SkitStage, ch: Character, dir = ch.dir): void {
  const seat = ownSeat(stage, ch);
  const isHome = seat !== undefined && isSameTile(tileOf(ch), seatTile(seat));
  ch.x = ch.tileCol * TILE_SIZE + TILE_SIZE / 2;
  ch.y = ch.tileRow * TILE_SIZE + TILE_SIZE / 2;
  ch.moveProgress = 0;
  ch.state = isHome ? CharacterState.TYPE : CharacterState.IDLE;
  ch.dir = isHome ? seat.facingDir : dir;
  ch.frame = 0;
  ch.frameTimer = 0;
}

/** 演完放人：坐著的休息一下，站著的用平常的速度走回自己的位子。 */
function release(stage: SkitStage, ch: Character): void {
  ch.act = null;
  const seat = ownSeat(stage, ch);
  if (!seat) return;
  if (ch.state === CharacterState.TYPE) {
    restInChair(ch);
    return;
  }
  const path = routeTo({ stage, ch, to: seatTile(seat) });
  if (!path) return;
  ch.path = path;
  ch.state = CharacterState.WALK;
}

/** 還在戲裡：沒有正事、沒被使用者叫去別處。 */
function isStillActing(stage: SkitStage, { id, path }: Member): boolean {
  const ch = stage.characters.get(id);
  return (
    ch !== undefined &&
    ch.path === path &&
    !ch.isActive &&
    !ch.gesture &&
    !ch.turnFailedSec &&
    !ch.usageLimit &&
    !ch.matrixEffect &&
    !stage.isWaiting(ch)
  );
}

/** 立刻收場（關燈、省電、換佈置、關掉開關，或有人得去忙了）。 */
export function endSkit(skit: Skit, stage: SkitStage): void {
  for (const member of skit.members) {
    const ch = stage.characters.get(member.id);
    if (!ch) continue;
    // 有正事的只要放開：接下來去哪裡由平常的規則決定
    if (isStillActing(stage, member)) release(stage, ch);
    else ch.act = null;
  }
}

const enter = (skit: Skit, phase: SkitPhase, members = skit.members): Skit => ({
  ...skit,
  phase,
  elapsedSec: 0,
  members,
});

/** 裝忙被發現（使用者切到誰的終端機、或在那裡打字）：兩個都嚇一跳，接著彈回座位。 */
export function catchSkit(skit: Skit, { stage, id }: { stage: SkitStage; id: number }): Skit {
  const isCaught =
    skit.kind === 'busy' &&
    (skit.phase === 'gather' || skit.phase === 'perform') &&
    skit.members.some((member) => member.id === id);
  if (!isCaught) return skit;
  for (const member of skit.members) {
    const ch = stage.characters.get(member.id);
    if (ch) act(ch, 'startle');
  }
  return enter(skit, 'startle');
}

/** 散場回自己的位子；沒有位子或走不到，裝忙的留在原地，偷看的隨便找個地方晃過去。 */
function headHome(skit: Skit, stage: SkitStage): Skit {
  const isPeek = skit.kind === 'peek';
  const members = skit.members.map(({ id }) => {
    const ch = stage.characters.get(id)!;
    const seat = ownSeat(stage, ch);
    const home = seat ? routeTo({ stage, ch, to: seatTile(seat) }) : null;
    const [elsewhere] = isPeek && !home ? fromRandom(stage.walkableTiles, stage.roll()) : [];
    const away = elsewhere ? routeTo({ stage, ch, to: elsewhere }) : null;
    // 嚇到時可能停在兩格中間：沒有路也要把那一步走完
    const path = home ?? away ?? (ch.moveProgress > 0 ? ch.path.slice(0, 1) : []);
    return setOff({ ch, path }, isPeek ? 'slink' : 'dash');
  });
  return enter(skit, 'leave', members);
}

/** 兩個人輪流指螢幕、點頭。 */
function pretendToWork(skit: Skit, stage: SkitStage): void {
  const host = stage.characters.get(skit.hostId);
  const seat = host && ownSeat(stage, host);
  if (!seat) return;
  const screen = tileBy(seat, { ahead: 1, side: 0 });
  const turn = Math.floor(skit.elapsedSec / SKIT_TAKE_TURNS_SEC) % skit.members.length;
  skit.members.forEach(({ id }, index) => {
    const ch = stage.characters.get(id)!;
    act(ch, index === turn ? 'point' : 'nod', screen.col < ch.tileCol);
  });
}

/** 散場中的一個人：到了位子就坐好裝沒事一下；回傳它是不是還沒收完。 */
function isLeaving(stage: SkitStage, ch: Character): boolean {
  if (ch.path.length > 0) return true;
  if (ch.act?.kind === 'dash') {
    stand(stage, ch);
    act(ch, 'innocent');
    return true;
  }
  if (ch.act?.kind === 'innocent' && ch.act.elapsedSec < SKIT_INNOCENT_SEC) return true;
  if (ch.act?.kind === 'slink') stand(stage, ch);
  release(stage, ch);
  return false;
}

function stepLeaving(skit: Skit, stage: SkitStage): Skit | null {
  const members = skit.members.filter(({ id }) => isLeaving(stage, stage.characters.get(id)!));
  return members.length > 0 ? { ...skit, members } : null;
}

/** 到定點了：面向螢幕（或偷看的對象）開演；吃點心的面向大家，忙的人聞到回頭看一眼。 */
function takePlaces(skit: Skit, stage: SkitStage): Skit {
  const facing = ownSeat(stage, stage.characters.get(skit.hostId)!)?.facingDir;
  for (const { id } of skit.members) {
    const ch = stage.characters.get(id)!;
    stand(stage, ch, skit.kind === 'snack' ? Direction.DOWN : facing);
    if (skit.kind === 'peek') act(ch, 'peek');
    if (skit.kind === 'snack') act(ch, 'eat');
  }
  if (skit.kind === 'snack') {
    for (const ch of stage.characters.values()) {
      if (!isBusyAtDesk(stage, ch)) continue;
      ch.glanceSec = GLANCE_SEC;
      ch.glanceDir = Direction.DOWN;
    }
  }
  return enter(skit, 'perform');
}

/** 推進一格；演完了回 null（人都已經放掉）。 */
export function stepSkit(
  current: Skit,
  { stage, dt }: { stage: SkitStage; dt: number },
): Skit | null {
  const isScattering = current.phase === 'startle' || current.phase === 'leave';
  const staying = current.members.filter((member) => isStillActing(stage, member));
  if (staying.length < current.members.length) {
    if (!isScattering) {
      endSkit(current, stage);
      return null;
    }
    // 散場時各走各的：有正事的先去忙，另一個照樣跑回去
    for (const member of current.members) {
      const ch = stage.characters.get(member.id);
      if (ch && !staying.includes(member)) ch.act = null;
    }
  }
  const skit = { ...current, elapsedSec: current.elapsedSec + dt, members: staying };
  if (skit.phase === 'startle') {
    return skit.elapsedSec < SKIT_STARTLE_SEC ? skit : headHome(skit, stage);
  }
  if (skit.phase === 'leave') return stepLeaving(skit, stage);

  // 忙的那位停下來了：裝沒事溜走
  const isTargetDone =
    skit.kind === 'peek' && !isBusyAtDesk(stage, stage.characters.get(skit.hostId));
  if (isTargetDone) return headHome(skit, stage);

  if (skit.phase === 'gather') {
    if (staying.every(({ path }) => path.length === 0)) return takePlaces(skit, stage);
    // 先到的在原地等：不要停在走路的那一格
    for (const { id, path } of staying) {
      const ch = stage.characters.get(id)!;
      if (path.length === 0 && ch.state === CharacterState.WALK) stand(stage, ch);
    }
    if (skit.elapsedSec < SKIT_GATHER_MAX_SEC) return skit;
    endSkit(skit, stage);
    return null;
  }
  if (skit.kind === 'peek') {
    return skit.elapsedSec < SKIT_PEEK_SEC ? skit : headHome(skit, stage);
  }
  if (skit.elapsedSec >= (skit.kind === 'snack' ? SNACK_SEC : SKIT_BUSY_SEC)) {
    endSkit(skit, stage);
    return null;
  }
  if (skit.kind === 'snack') return skit;
  pretendToWork(skit, stage);
  return skit;
}
