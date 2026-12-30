/**
 * 辦公室寵物的花樣：打瞌睡、被摸的反應、兩隻互相追著玩。
 * 走路與閒晃仍在 petEntity.ts；這裡只決定「現在要做哪一個花樣」。
 */

import {
  PET_HOP_PX,
  PET_HOP_SEC,
  PET_PLAY_PAUSE_MAX_SEC,
  PET_PLAY_PAUSE_MIN_SEC,
  PET_PLAY_ROUNDS,
  PET_PLAY_TIMEOUT_SEC,
  PET_POKE_WINDOW_SEC,
  PET_POKES_FOR_ZOOMIES,
  PET_SPIN_SEC,
  PET_ZOOMIES_RUNS,
} from '../../constants.js';
import type { Pet } from '../types.js';
import { Direction, PetState } from '../types.js';

type Tile = { col: number; row: number };

const SPIN = [Direction.DOWN, Direction.LEFT, Direction.UP, Direction.RIGHT] as const;
const SPINS_PER_SEC = 10;

export const isAsleep = (pet: Pet): boolean => (pet.napSec ?? 0) > 0;

/** 跳起來離地多高（畫面用）。 */
export const petLift = (pet: Pet): number =>
  pet.hopSec ? Math.round(Math.sin((Math.PI * pet.hopSec) / PET_HOP_SEC) * PET_HOP_PX) : 0;

/** 推進跳、轉圈、睡覺的時間；回傳 true 代表這一格牠忙著，不用走也不用想下一步。 */
export function tickPetTricks(pet: Pet, dt: number): boolean {
  if (pet.hopSec) pet.hopSec = Math.max(0, pet.hopSec - dt);
  if (pet.pokeSec) {
    pet.pokeSec = Math.max(0, pet.pokeSec - dt);
    if (pet.pokeSec === 0) pet.pokes = 0;
  }
  if (pet.spinSec) {
    pet.spinSec = Math.max(0, pet.spinSec - dt);
    pet.dir = SPIN[Math.floor(pet.spinSec * SPINS_PER_SEC) % SPIN.length];
    return true;
  }
  if (!pet.napSec) return false;
  pet.napSec = Math.max(0, pet.napSec - dt);
  return true;
}

/** 被點了一下：睡著的叫醒；跳一下；短時間連點幾下就開心到轉圈、滿場跑。 */
export function pokePet(pet: Pet): void {
  pet.napSec = 0;
  pet.hopSec = PET_HOP_SEC;
  pet.pokes = (pet.pokes ?? 0) + 1;
  pet.pokeSec = PET_POKE_WINDOW_SEC;
  if (pet.pokes < PET_POKES_FOR_ZOOMIES) return;
  pet.pokes = 0;
  pet.spinSec = PET_SPIN_SEC;
  pet.zoomies = PET_ZOOMIES_RUNS;
}

// ── 兩隻一起玩 ──────────────────────────────────────────────────

/** 追逐中：追到後換另一隻逃，幾輪之後碰鼻子。 */
export interface PetGame {
  chaserId: string;
  runnerId: string;
  rounds: number;
  elapsedSec: number;
}

export interface PetPlay {
  waitSec: number;
  game: PetGame | null;
}

const pause = () =>
  PET_PLAY_PAUSE_MIN_SEC + Math.random() * (PET_PLAY_PAUSE_MAX_SEC - PET_PLAY_PAUSE_MIN_SEC);

export const newPetPlay = (): PetPlay => ({ waitSec: pause(), game: null });

const isFree = (pet: Pet) => pet.state === PetState.IDLE && !isAsleep(pet) && !pet.spinSec;
const gap = (a: Tile, b: { tileCol: number; tileRow: number }) =>
  Math.abs(a.col - b.tileCol) + Math.abs(a.row - b.tileRow);
const tileOf = (pet: Pet): Tile => ({ col: pet.tileCol, row: pet.tileRow });

export interface PetStage {
  pets: readonly Pet[];
  walkableTiles: readonly Tile[];
  send: (pet: Pet, goal: Tile) => void;
  greet: (pet: Pet) => void;
}

/** 走到 `target` 旁邊的格子（不踩在牠身上）。 */
function approach(stage: PetStage, pet: Pet, target: Pet): void {
  const [beside] = stage.walkableTiles
    .filter((tile) => gap(tile, target) > 0)
    .sort((a, b) => gap(a, target) - gap(b, target) || gap(a, pet) - gap(b, pet));
  if (beside) stage.send(pet, beside);
}

function start(stage: PetStage): PetGame | null {
  const free = stage.pets.filter(isFree);
  if (free.length < 2) return null;
  const chaser = free[Math.floor(Math.random() * free.length)];
  const others = free.filter((pet) => pet !== chaser);
  const runner = others[Math.floor(Math.random() * others.length)];
  approach(stage, chaser, runner);
  return { chaserId: chaser.id, runnerId: runner.id, rounds: PET_PLAY_ROUNDS, elapsedSec: 0 };
}

function advance(stage: PetStage, game: PetGame, dt: number): PetGame | null {
  const chaser = stage.pets.find((pet) => pet.id === game.chaserId);
  const runner = stage.pets.find((pet) => pet.id === game.runnerId);
  const elapsedSec = game.elapsedSec + dt;
  if (!chaser || !runner || elapsedSec > PET_PLAY_TIMEOUT_SEC) return null;
  if (!isFree(chaser)) return { ...game, elapsedSec };
  if (gap(tileOf(chaser), runner) > 1 || !isFree(runner)) {
    approach(stage, chaser, runner);
    return { ...game, elapsedSec };
  }
  if (game.rounds === 0) {
    stage.greet(chaser);
    stage.greet(runner);
    return null;
  }
  // 被追到了：換牠當鬼，原本的鬼逃
  const away = stage.walkableTiles[Math.floor(Math.random() * stage.walkableTiles.length)];
  stage.send(chaser, away);
  return { chaserId: runner.id, runnerId: chaser.id, rounds: game.rounds - 1, elapsedSec };
}

export function stepPetPlay(play: PetPlay, stage: PetStage, dt: number): PetPlay {
  if (play.game) {
    const game = advance(stage, play.game, dt);
    return game ? { ...play, game } : newPetPlay();
  }
  const waitSec = play.waitSec - dt;
  if (waitSec > 0) return { ...play, waitSec };
  return { waitSec: pause(), game: start(stage) };
}
