import { afterEach, beforeAll, describe, expect, it } from 'vitest';

import {
  DIZZY_SEC,
  POSE_COLORS,
  SKIT_BUSY_SEC,
  SKIT_GATHER_MAX_SEC,
  SKIT_INNOCENT_SEC,
  SKIT_PEEK_SEC,
  SKIT_STARTLE_SEC,
  SNACK_SEC,
} from '../src/constants.js';
import { PEEK_EYES, poseOf } from '../src/office/engine/characterPoses.js';
import { OfficeState } from '../src/office/engine/officeState.js';
import { createPet } from '../src/office/engine/petEntity.js';
import { isAsleep, petLift, pokePet, tickPetTricks } from '../src/office/engine/petPlay.js';
import { spotsBehind, spotsBeside } from '../src/office/engine/skits.js';
import type { LoadedAssetData } from '../src/office/layout/furnitureCatalog.js';
import { buildDynamicCatalog } from '../src/office/layout/furnitureCatalog.js';
import { turnLightsOff, turnLightsOn } from '../src/office/lights.js';
import type { ActKind, Character, OfficeLayout, SpriteData } from '../src/office/types.js';
import { CharacterState, Direction, PetState, TILE_SIZE, TileType } from '../src/office/types.js';
import { emitTypingKey } from '../src/typing/typingKeys.js';

type CatalogAsset = LoadedAssetData['catalog'][number];
const asset = (id: string, category: string, extra: Partial<CatalogAsset> = {}): CatalogAsset => ({
  id,
  label: id,
  category,
  width: TILE_SIZE,
  height: TILE_SIZE,
  footprintW: 1,
  footprintH: 1,
  isDesk: category === 'desks',
  ...extra,
});
const OFF: SpriteData = [['off']];
const ON: SpriteData = [['on']];
const FRAME_SEC = 1 / 30;
const blank: SpriteData = Array.from({ length: 32 }, () => new Array<string>(16).fill(''));

beforeAll(() => {
  const pc = { groupId: 'PC', canPlaceOnSurfaces: true, orientation: 'front' };
  const catalog = [
    asset('DESK', 'desks'),
    asset('PC_ON', 'electronics', { ...pc, state: 'on' }),
    asset('PC_OFF', 'electronics', { ...pc, state: 'off' }),
    asset('CHAIR', 'chairs', { orientation: 'back' }),
  ];
  const sprites = Object.fromEntries(catalog.map(({ id }) => [id, id === 'PC_ON' ? ON : OFF]));
  expect(buildDynamicCatalog({ catalog, sprites })).toBeTruthy();
});
afterEach(turnLightsOn);

/** 一排桌子，椅子在桌子下面、面向上；每張隔四格。 */
function layout({ desks, isWalled = false }: { desks: number; isWalled?: boolean }): OfficeLayout {
  const cols = 4 * desks + 2;
  const rows = 8;
  const tiles = new Array<TileType>(cols * rows).fill(TileType.FLOOR_1);
  // 每張桌子之間隔一道牆：誰也走不到別人那裡
  if (isWalled) {
    for (let row = 0; row < rows; row++) {
      for (let col = 4; col < cols; col += 4) tiles[row * cols + col] = TileType.WALL;
    }
  }
  const furniture = Array.from({ length: desks }, (_, index) => {
    const col = 2 + index * 4;
    return [
      { uid: `desk${index}`, type: 'DESK', col, row: 2 },
      { uid: `pc${index}`, type: 'PC_OFF', col, row: 2 },
      { uid: `chair${index}`, type: 'CHAIR', col, row: 3 },
    ];
  }).flat();
  return { version: 1, cols, rows, tiles, furniture };
}

/** agent 1、2、3… 各坐一張椅子；busy 裡的在工作，其他閒著坐著。 */
function officeWith({
  agents,
  busy = [],
  isWalled,
}: {
  agents: number;
  busy?: number[];
  isWalled?: boolean;
}) {
  const office = new OfficeState(layout({ desks: agents, isWalled }));
  const people = Array.from({ length: agents }, (_, index) => {
    const id = index + 1;
    office.addAgent(id, 0, 0, `chair${index}`, true);
    if (!busy.includes(id)) office.restAgent(id);
    return office.characters.get(id)!;
  });
  return { office, people };
}

function runUntil(office: OfficeState, isDone: () => boolean, maxSec = SKIT_GATHER_MAX_SEC): void {
  for (let t = 0; t < maxSec && !isDone(); t += FRAME_SEC) office.update(FRAME_SEC);
  expect(isDone()).toBe(true);
}
function run(office: OfficeState, seconds: number): void {
  for (let t = 0; t < seconds; t += FRAME_SEC) office.update(FRAME_SEC);
}
const isSeated = (office: OfficeState, ch: Character): boolean => {
  const seat = office.seats.get(ch.seatId!)!;
  return (
    ch.state === CharacterState.TYPE && ch.tileCol === seat.seatCol && ch.tileRow === seat.seatRow
  );
};
const isScreenOn = (office: OfficeState): boolean =>
  office.furniture.some(({ sprite }) => sprite[0][0] === 'on');
const kinds = (people: Character[]) => people.map(({ act }) => act?.kind);

describe('站的位置', () => {
  const seat = { uid: 'a', seatCol: 5, seatRow: 5, assigned: true };
  it('裝忙站兩側或斜後方，偷看先站正後方；四個方向都對', () => {
    const behind = {
      [Direction.UP]: { col: 5, row: 6 },
      [Direction.DOWN]: { col: 5, row: 4 },
      [Direction.LEFT]: { col: 6, row: 5 },
      [Direction.RIGHT]: { col: 4, row: 5 },
    };
    for (const facingDir of Object.values(Direction)) {
      expect(spotsBehind({ ...seat, facingDir })[0]).toEqual(behind[facingDir]);
      const front = { col: 10 - behind[facingDir].col, row: 10 - behind[facingDir].row };
      const all = [...spotsBeside({ ...seat, facingDir }), ...spotsBehind({ ...seat, facingDir })];
      expect(all).not.toContainEqual(front);
      expect(all).not.toContainEqual({ col: 5, row: 5 });
      for (const { col, row } of all) {
        expect(Math.max(Math.abs(col - 5), Math.abs(row - 5))).toBe(1);
      }
    }
  });
});

describe('裝忙', () => {
  function pretending() {
    const { office, people } = officeWith({ agents: 2 });
    expect(office.startSkit('busy')).toBe(true);
    runUntil(office, () => people.some(({ act }) => act?.kind === 'point'));
    return { office, people };
  }

  it('湊到同一張桌子，輪流指螢幕，螢幕打開；演完各自回座位', () => {
    const { office, people } = pretending();
    const host = people.find((ch) => isSeated(office, ch))!;
    const guest = people.find((ch) => ch !== host)!;
    expect(guest.state).toBe(CharacterState.IDLE);
    expect(Math.abs(guest.tileCol - host.tileCol)).toBe(1);
    expect(guest.tileRow).toBe(host.tileRow);
    expect(guest.dir).toBe(Direction.UP);
    expect(kinds(people).sort()).toEqual(['nod', 'point']);
    expect(isScreenOn(office)).toBe(true);

    const first = people.find(({ act }) => act?.kind === 'point');
    runUntil(office, () => people.some((ch) => ch !== first && ch.act?.kind === 'point'));

    runUntil(office, () => office.playingSkit === null, SKIT_BUSY_SEC + 1);
    expect(kinds(people)).toEqual([undefined, undefined]);
    run(office, FRAME_SEC);
    expect(isScreenOn(office)).toBe(false);
    runUntil(office, () => people.every((ch) => isSeated(office, ch)));
  });

  it.each(['切到終端機', '打字'])('%s就被發現：嚇一跳、很快衝回座位坐好', (how) => {
    const { office, people } = pretending();
    if (how === '打字') emitTypingKey(2);
    else office.catchSkit(2);
    expect(kinds(people)).toEqual(['startle', 'startle']);
    runUntil(office, () => people.every((ch) => isSeated(office, ch)), SKIT_STARTLE_SEC + 1);
    expect(people.map(({ dir }) => dir)).toEqual([Direction.UP, Direction.UP]);
    runUntil(office, () => office.playingSkit === null, SKIT_INNOCENT_SEC + 1);
    expect(kinds(people)).toEqual([undefined, undefined]);
    // 收場後打字不再有反應
    emitTypingKey(2);
    expect(kinds(people)).toEqual([undefined, undefined]);
  });

  it('還在走過去的路上被發現也散開，不會瞬間移動', () => {
    const { office, people } = officeWith({ agents: 2 });
    office.startSkit('busy');
    run(office, 0.5);
    office.catchSkit(1);
    const before = people.map(({ x, y }) => ({ x, y }));
    office.update(FRAME_SEC);
    expect(people.map(({ x, y }) => ({ x, y }))).toEqual(before);
    for (let t = 0; t < 2; t += FRAME_SEC) {
      const last = people.map(({ x, y }) => ({ x, y }));
      office.update(FRAME_SEC);
      people.forEach(({ x, y }, index) => {
        expect(Math.hypot(x - last[index].x, y - last[index].y)).toBeLessThan(TILE_SIZE / 2);
      });
    }
    expect(people.every((ch) => isSeated(office, ch))).toBe(true);
  });

  it('看的是別人就繼續演', () => {
    const { office, people } = officeWith({ agents: 3, busy: [3] });
    office.startSkit('busy');
    office.catchSkit(3);
    expect(kinds(people)).toEqual(['gather', 'gather', undefined]);
  });

  it('被發現後其中一個開始工作：它去忙，另一個照樣坐好', () => {
    const { office, people } = pretending();
    office.catchSkit(1);
    office.setAgentActive(1, true);
    office.update(FRAME_SEC);
    expect(people[0].act).toBeNull();
    expect(people[1].act?.kind).toBe('startle');
    runUntil(office, () => office.playingSkit === null);
    expect(isSeated(office, people[1])).toBe(true);
    runUntil(office, () => isSeated(office, people[0]));
  });

  it('演到一半有人開始工作、舉手，或被使用者叫走，就收場', () => {
    const interruptions: Array<(office: OfficeState) => void> = [
      (office) => office.setAgentActive(1, true),
      (office) => office.showPermissionBubble(1),
      (office) => office.setTurnFailed(1, true),
      (office) => expect(office.walkToTile(1, 0, 7)).toBe(true),
    ];
    for (const interrupt of interruptions) {
      const { office, people } = pretending();
      interrupt(office);
      office.update(FRAME_SEC);
      expect(office.playingSkit).toBeNull();
      expect(people.every(({ act }) => !act)).toBe(true);
    }
  });
});

describe('偷看', () => {
  function peeking() {
    const { office, people } = officeWith({ agents: 2, busy: [1] });
    const [target, peeker] = people;
    expect(office.startSkit('peek')).toBe(true);
    expect(peeker.act?.kind).toBe('sneak');
    runUntil(office, () => peeker.act?.kind === 'peek');
    return { office, target, peeker };
  }

  it('走到忙的人正後方，面向他探頭，頭上有眼睛；不打擾他', () => {
    const { office, target, peeker } = peeking();
    expect({ col: peeker.tileCol, row: peeker.tileRow }).toEqual({
      col: target.tileCol,
      row: target.tileRow + 1,
    });
    expect(peeker.dir).toBe(Direction.UP);
    expect(poseOf(peeker, blank)!.props.map(({ sprite }) => sprite)).toEqual([PEEK_EYES]);
    expect(target.act).toBeUndefined();
    expect(isSeated(office, target)).toBe(true);
  });

  it('忙的人停下來、或在等使用者，就哼著歌溜走', () => {
    const stops: Array<(office: OfficeState) => void> = [
      (office) => office.setAgentActive(1, false),
      (office) => office.showPermissionBubble(1),
    ];
    for (const stop of stops) {
      const { office, peeker } = peeking();
      stop(office);
      office.update(FRAME_SEC);
      expect(peeker.act?.kind).toBe('slink');
      runUntil(office, () => office.playingSkit === null);
      expect(isSeated(office, peeker)).toBe(true);
    }
  });

  it('一直沒停也不會看太久', () => {
    const { office, peeker } = peeking();
    runUntil(office, () => peeker.act?.kind === 'slink', SKIT_PEEK_SEC + 1);
  });

  it('偷看的人開始工作就放開，自己走回座位', () => {
    const { office, peeker } = peeking();
    office.setAgentActive(2, true);
    office.update(FRAME_SEC);
    expect(office.playingSkit).toBeNull();
    runUntil(office, () => isSeated(office, peeker));
  });
});

describe('什麼時候不演', () => {
  it('人不夠、沒人在忙、已經在演', () => {
    expect(officeWith({ agents: 1 }).office.startSkit('busy')).toBe(false);
    expect(officeWith({ agents: 2, busy: [1] }).office.startSkit('busy')).toBe(false);
    expect(officeWith({ agents: 2 }).office.startSkit('peek')).toBe(false);
    expect(officeWith({ agents: 2, busy: [1, 2] }).office.startSkit('peek')).toBe(false);
    const { office } = officeWith({ agents: 4, busy: [4] });
    expect(office.startSkit('busy')).toBe(true);
    expect(office.startSkit('peek')).toBe(false);
  });

  it('舉手、抱頭、頭上有泡泡的不上場，舉手的也不被偷看', () => {
    const excuses: Array<(office: OfficeState) => void> = [
      (office) => office.showPermissionBubble(2),
      (office) => office.setTurnFailed(2, true),
      (office) => office.showWaitingBubble(2),
    ];
    for (const excuse of excuses) {
      const { office } = officeWith({ agents: 2 });
      excuse(office);
      expect(office.startSkit('busy')).toBe(false);
    }
    const { office } = officeWith({ agents: 2, busy: [1] });
    office.showPermissionBubble(1);
    expect(office.startSkit('peek')).toBe(false);
  });

  it('走不到就不演，誰都不動', () => {
    const { office, people } = officeWith({ agents: 2, isWalled: true });
    expect(office.startSkit('busy')).toBe(false);
    office.setAgentActive(1, true);
    expect(office.startSkit('peek')).toBe(false);
    expect(people.every((ch) => !ch.act && ch.path.length === 0)).toBe(true);
  });

  it('關燈、省電不開演；演到一半關燈或省電就收掉', () => {
    const { office, people } = officeWith({ agents: 2 });
    turnLightsOff();
    expect(office.startSkit('busy')).toBe(false);
    turnLightsOn();
    office.isPoseless = true;
    expect(office.startSkit('busy')).toBe(false);
    office.isPoseless = false;

    expect(office.startSkit('busy')).toBe(true);
    run(office, 1);
    turnLightsOff();
    office.update(FRAME_SEC);
    expect(office.playingSkit).toBeNull();
    runUntil(office, () => people.every((ch) => isSeated(office, ch)));
    turnLightsOn();

    expect(office.startSkit('busy')).toBe(true);
    office.isPoseless = true;
    office.update(FRAME_SEC);
    expect(office.playingSkit).toBeNull();
  });

  it('演到一半換佈置或角色離開，不會留下還在演的人', () => {
    const { office, people } = officeWith({ agents: 2 });
    office.startSkit('busy');
    run(office, 1);
    office.rebuildFromLayout(office.getLayout());
    expect(office.playingSkit).toBeNull();
    expect(kinds(people)).toEqual([undefined, undefined]);
    runUntil(office, () => people.every((ch) => isSeated(office, ch)));

    expect(office.startSkit('busy')).toBe(true);
    office.removeAgent(1);
    office.update(FRAME_SEC);
    expect(office.playingSkit).toBeNull();
    expect(people[1].act).toBeNull();
  });
});

describe('演技', () => {
  it('每一種從頭到尾的數值都畫得出來', () => {
    const { people } = officeWith({ agents: 1 });
    const [ch] = people;
    const acts: ActKind[] = [
      ...(['gather', 'point', 'nod', 'startle', 'dash'] as const),
      ...(['innocent', 'sneak', 'peek', 'slink'] as const),
    ];
    for (const kind of acts) {
      for (const dir of Object.values(Direction)) {
        for (let elapsedSec = 0; elapsedSec < 20; elapsedSec += 0.17) {
          ch.dir = dir;
          ch.act = { kind, elapsedSec, isPointingLeft: dir === Direction.DOWN };
          const pose = poseOf(ch, blank);
          if (!pose) continue;
          for (const value of [pose.dx, pose.dy, pose.scaleX, pose.scaleY]) {
            expect(Number.isFinite(value)).toBe(true);
          }
          for (const { x, y, alpha } of pose.props) {
            expect(Number.isInteger(x) && Number.isInteger(y)).toBe(true);
            expect(alpha).toBeGreaterThanOrEqual(0);
            expect(alpha).toBeLessThanOrEqual(1);
          }
        }
      }
    }
  });

  it('眼睛照指定的圖：10×6 加一格描邊', () => {
    expect(PEEK_EYES).toHaveLength(8);
    expect(PEEK_EYES.every((row) => row.length === 12)).toBe(true);
    expect(new Set(PEEK_EYES.flat())).toEqual(
      new Set(['', POSE_COLORS.eyeOutline, POSE_COLORS.eyeWhite]),
    );
  });
});

describe('下午點心', () => {
  it('閒著的聚在一起吃，忙的人回頭看一眼，吃完回座位', () => {
    const { office, people } = officeWith({ agents: 3, busy: [3] });
    const [first, second, busy] = people;
    expect(office.startSkit('snack')).toBe(true);
    runUntil(office, () => [first, second].every(({ act }) => act?.kind === 'eat'));
    expect([first.dir, second.dir]).toEqual([Direction.DOWN, Direction.DOWN]);
    expect(busy.glanceSec).toBeGreaterThan(0);
    runUntil(office, () => office.playingSkit === null, SNACK_SEC + 1);
    runUntil(office, () => [first, second].every((ch) => isSeated(office, ch)));
  });
});

describe('拎起小人', () => {
  it('拎著跟游標走，放下暈一下，再走回自己的座位', () => {
    const { office, people } = officeWith({ agents: 1 });
    const [ch] = people;
    expect(office.liftCharacter(ch.id)).toBe(true);
    office.carryCharacter(ch.id, 20, 20);
    run(office, 1);
    expect([ch.x, ch.act?.kind]).toEqual([20, 'held']);
    office.dropCharacter(ch.id);
    expect([ch.isHeld, ch.act?.kind]).toEqual([false, 'dizzy']);
    run(office, DIZZY_SEC + FRAME_SEC);
    expect(ch.act).toBeNull();
    runUntil(office, () => isSeated(office, ch));
  });
});

describe('看球', () => {
  it('閒著的轉頭看，忙的不理', () => {
    const { office, people } = officeWith({ agents: 2, busy: [2] });
    const [idle, busy] = people;
    office.watchPoint(idle.x - 200, idle.y);
    expect(idle.glanceDir).toBe(Direction.LEFT);
    expect(busy.glanceSec ?? 0).toBe(0);
    run(office, 1);
    expect(idle.glanceSec).toBe(0);
  });
});

describe('丟球時的辦公室寵物', () => {
  it('跑去落點旁邊，叼回來時冒愛心', () => {
    const { office } = officeWith({ agents: 1 });
    const [goal] = office.walkableTiles;
    const far = office.walkableTiles[office.walkableTiles.length - 1];
    const pet = createPet('p', 0, far.col, far.row);
    office.pets.push(pet);
    office.petsNotice((goal.col + 0.5) * TILE_SIZE, (goal.row + 1) * TILE_SIZE);
    const gap = () => Math.abs(pet.tileCol - goal.col) + Math.abs(pet.tileRow - goal.row);
    runUntil(office, () => pet.state === PetState.IDLE && gap() === 1, 30);
    office.petsCheer();
    expect(pet.bubbleType).toBe('heart');
  });
});

describe('寵物的花樣', () => {
  it('點一下叫醒並跳起來；連點三下開心到轉圈跑', () => {
    const pet = createPet('p', 0, 1, 1);
    pet.napSec = 10;
    pokePet(pet);
    expect(isAsleep(pet)).toBe(false);
    tickPetTricks(pet, 0.2);
    expect(petLift(pet)).toBeGreaterThan(0);
    pokePet(pet);
    expect(pet.zoomies ?? 0).toBe(0);
    pokePet(pet);
    expect(pet.zoomies).toBeGreaterThan(0);
    expect(pet.spinSec).toBeGreaterThan(0);
  });
});
