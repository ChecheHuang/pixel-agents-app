import { chooseLook } from '../../../../core/src/paletteUtils.js';
import {
  CARRY_FEET_BELOW_POINTER_PX,
  CHARACTER_HIT_HALF_WIDTH,
  CHARACTER_HIT_HEIGHT,
  CHARACTER_SITTING_OFFSET_PX,
  DISMISS_BUBBLE_FAST_FADE_SEC,
  DIZZY_SEC,
  FURNITURE_ANIM_INTERVAL_SEC,
  INACTIVE_SEAT_TIMER_MIN_SEC,
  INACTIVE_SEAT_TIMER_RANGE_SEC,
  MAX_PET_ID_LENGTH,
  PET_BALL_REACH_PX,
  PET_BATTING_NAMES,
  PET_HIT_HALF_WIDTH,
  PET_HIT_HEIGHT,
  TURN_FAILED_POSE_SEC,
  WAITING_BUBBLE_DURATION_SEC,
  WATCH_HOLD_SEC,
} from '../../constants.js';
import { onTypingKey } from '../../typing/typingKeys.js';
import { waitingKindOf } from '../agentActivity.js';
import { contextUsedShare } from '../contextGauge.js';
import { getAnimationFrames, getCatalogEntry, getOnStateType } from '../layout/furnitureCatalog.js';
import {
  createDefaultLayout,
  getBlockedTiles,
  layoutToFurnitureInstances,
  layoutToSeats,
  layoutToTileMap,
} from '../layout/layoutSerializer.js';
import { findPath, getWalkableTiles, isWalkable } from '../layout/tileMap.js';
import { pairWorkstations } from '../layout/workstations.js';
import { areLightsOff } from '../lights.js';
import { getPetCount, getPetName } from '../sprites/petSpriteData.js';
import { getLoadedCharacterCount } from '../sprites/spriteData.js';
import type {
  Character,
  FurnitureInstance,
  MotionKind,
  OfficeLayout,
  Pet,
  PlacedFurniture,
  PlacedPet,
  Seat,
  TileType as TileTypeVal,
  ToolActivity,
} from '../types.js';
import { CharacterState, Direction, PetState, TILE_SIZE } from '../types.js';
import { tickBlink } from './blink.js';
import { canPlayMotion, tickPose } from './characterPoses.js';
import {
  createCharacter,
  restInChair,
  updateActor,
  updateCharacter,
  updateHelper,
} from './characters.js';
import { advanceMatrixEffect, startMatrixEffect } from './matrixEffectState.js';
import { createPet, sendPet, updatePet } from './petEntity.js';
import { isAsleep, newPetPlay, pokePet, stepPetPlay } from './petPlay.js';
import { anchorTile, closestFreeSeat } from './seatPlacement.js';
import type { Skit, SkitKind, SkitStage } from './skits.js';
import { castSkit, catchSkit, endSkit, isBusyAtDesk, stepSkit } from './skits.js';
import type { Cat, Overlay, Plane } from './visitors.js';
import {
  catOverlay,
  comeIn,
  hasLanded,
  isOnCat,
  planeOverlay,
  shoo,
  snoreOverlay,
  stepCat,
} from './visitors.js';

/** Whether a character sits in a chair: helpers stand by their lead, and a
 *  departing character is leaving. */
function takesSeat(ch: Character): boolean {
  return !ch.isSubagent && ch.matrixEffect !== 'despawn';
}

type Tile = { col: number; row: number };

function sameSet<T>(a: ReadonlySet<T>, b: ReadonlySet<T>): boolean {
  return a.size === b.size && [...a].every((x) => b.has(x));
}

/** Score by steps from `from` (Manhattan distance). */
function manhattanFrom(from: Tile): (tile: Tile) => number {
  return (tile) => Math.abs(tile.col - from.col) + Math.abs(tile.row - from.row);
}

/** Score by rings around `home`: the 8 tiles around it before any 2 away, so
 *  helpers surround their lead instead of lining up beside it (a diagonal
 *  neighbour and a tile 2 straight away are equally far in steps). */
function ringsAround(home: Tile): (tile: Tile) => number {
  return (tile) => {
    const dc = Math.abs(tile.col - home.col);
    const dr = Math.abs(tile.row - home.row);
    return Math.max(dc, dr) * 1000 + dc + dr;
  };
}

export class OfficeState {
  layout: OfficeLayout;
  tileMap: TileTypeVal[][];
  seats: Map<string, Seat>;
  /** Seat uid → the uid of the PC that seat works at (workstations.ts). */
  seatWorkstations: Map<string, string> = new Map();
  /** The PCs lit in the current furniture instances. */
  private litPcs: ReadonlySet<string> = new Set();
  blockedTiles: Set<string>;
  furniture: FurnitureInstance[];
  walkableTiles: Array<{ col: number; row: number }>;
  characters: Map<number, Character> = new Map();
  pets: Pet[] = [];
  /** Accumulated time for furniture animation frame cycling */
  furnitureAnimTimer = 0;
  /** Each agent's tool rows (the UI's own list), read to tell who is waiting for the user. */
  agentTools: Readonly<Record<number, readonly ToolActivity[]>> = {};
  /** Seasonal decorations on the walls, drawn with the furniture but no part of the layout: the
   *  workshop's office-decor script sets them. */
  decor: FurnitureInstance[] = [];
  /** No gestures or idle motions at all (power save). */
  isPoseless = false;
  /** The skit being played (skits.ts), or null; at most one at a time. */
  private skit: Skit | null = null;
  /** Stops listening for the user typing at the ones pretending to work. */
  private stopWatchingTyping: (() => void) | null = null;
  private planes: Plane[] = [];
  private petPlay = newPetPlay();
  private petClock = 0;
  private cat: Cat | null = null;
  private _selectedAgentId: number | null = null;
  private readonly selectionListeners = new Set<(id: number | null) => void>();
  get selectedAgentId(): number | null {
    return this._selectedAgentId;
  }
  set selectedAgentId(id: number | null) {
    if (this._selectedAgentId === id) return;
    this._selectedAgentId = id;
    for (const listener of this.selectionListeners) listener(id);
  }
  /** Observe selectedAgentId changes. React (the card bars) subscribes so
   *  imperative canvas selection can drive card highlights — everything else
   *  about selection stays out of React state. Returns the unsubscribe. */
  subscribeSelection(listener: (id: number | null) => void): () => void {
    this.selectionListeners.add(listener);
    return () => this.selectionListeners.delete(listener);
  }
  cameraFollowId: number | null = null;
  hoveredAgentId: number | null = null;
  hoveredTile: { col: number; row: number } | null = null;
  /** Maps "parentId:toolId" → sub-agent character ID (negative) */
  subagentIdMap: Map<string, number> = new Map();
  /** Reverse lookup: sub-agent character ID → parent info */
  subagentMeta: Map<number, { parentAgentId: number; parentToolId: string }> = new Map();
  private nextSubagentId = -1;
  /** Where each sub-agent stood when a resync detached it ("parentId:toolId" →
   *  spot). A sub the resync replay re-creates returns there without a spawn
   *  effect; one it doesn't was stale and stays gone. */
  private resyncSubagentSpots = new Map<
    string,
    { x: number; y: number; tileCol: number; tileRow: number; dir: Character['dir'] }
  >();

  /**
   * directoryName → list of Area labels that Directory belongs to.
   * Populated by useExtensionMessages on `areaMappingsLoaded`. Consulted by
   * `findFreeSeat()` to bias new agents toward seats inside their Directory's Area.
   */
  areaMappings: Record<string, string[]> = {};

  setAreaMappings(mappings: Record<string, string[]>): void {
    this.areaMappings = mappings;
  }

  constructor(layout?: OfficeLayout) {
    this.layout = layout || createDefaultLayout();
    this.tileMap = layoutToTileMap(this.layout);
    this.seats = layoutToSeats(this.layout.furniture);
    this.seatWorkstations = pairWorkstations(this.seats, this.layout.furniture, getCatalogEntry);
    this.blockedTiles = getBlockedTiles(this.layout.furniture);
    this.furniture = layoutToFurnitureInstances(this.layout.furniture);
    this.walkableTiles = getWalkableTiles(this.tileMap, this.blockedTiles);
    // Pets are built last because they need walkableTiles populated for spawn.
    this.rebuildPetsFromLayout(this.layout);
  }

  /** Rebuild all derived state from a new layout. Reassigns existing characters.
   *  @param shift Optional pixel shift to apply when grid expands left/up */
  rebuildFromLayout(layout: OfficeLayout, shift?: { col: number; row: number }): void {
    // 位子要重排了，演到一半的先收掉
    this.stopSkit();
    this.layout = layout;
    this.tileMap = layoutToTileMap(layout);
    this.seats = layoutToSeats(layout.furniture);
    this.seatWorkstations = pairWorkstations(this.seats, layout.furniture, getCatalogEntry);
    this.blockedTiles = getBlockedTiles(layout.furniture);
    this.rebuildFurnitureInstances();
    this.walkableTiles = getWalkableTiles(this.tileMap, this.blockedTiles);

    // Shift character positions when grid expands left/up
    if (shift && (shift.col !== 0 || shift.row !== 0)) {
      for (const ch of this.characters.values()) {
        ch.tileCol += shift.col;
        ch.tileRow += shift.row;
        ch.x += shift.col * TILE_SIZE;
        ch.y += shift.row * TILE_SIZE;
        // Clear path since tile coords changed
        ch.path = [];
        ch.moveProgress = 0;
      }
    }

    // Shift pet positions when grid expands left/up
    if (shift && (shift.col !== 0 || shift.row !== 0)) {
      for (const pet of this.pets) {
        pet.tileCol += shift.col;
        pet.tileRow += shift.row;
        pet.x += shift.col * TILE_SIZE;
        pet.y += shift.row * TILE_SIZE;
        pet.path = [];
        pet.moveProgress = 0;
      }
    }

    // Reassign characters to new seats, preserving existing assignments when possible
    for (const seat of this.seats.values()) {
      seat.assigned = false;
    }

    // First pass: try to keep characters at their existing seats
    for (const ch of this.characters.values()) {
      if (ch.seatId && this.seats.has(ch.seatId)) {
        const seat = this.seats.get(ch.seatId)!;
        if (!seat.assigned) {
          seat.assigned = true;
          // Snap character to seat position
          ch.tileCol = seat.seatCol;
          ch.tileRow = seat.seatRow;
          const cx = seat.seatCol * TILE_SIZE + TILE_SIZE / 2;
          const cy = seat.seatRow * TILE_SIZE + TILE_SIZE / 2;
          ch.x = cx;
          ch.y = cy;
          ch.dir = seat.facingDir;
          continue;
        }
      }
      ch.seatId = null; // will be reassigned below
    }

    // Second pass: assign remaining characters to free seats
    for (const ch of this.characters.values()) {
      if (ch.seatId || !takesSeat(ch)) continue;
      const seatId = this.findFreeSeat(ch.directoryName);
      if (seatId) {
        this.seats.get(seatId)!.assigned = true;
        ch.seatId = seatId;
        const seat = this.seats.get(seatId)!;
        ch.tileCol = seat.seatCol;
        ch.tileRow = seat.seatRow;
        ch.x = seat.seatCol * TILE_SIZE + TILE_SIZE / 2;
        ch.y = seat.seatRow * TILE_SIZE + TILE_SIZE / 2;
        ch.dir = seat.facingDir;
      }
    }

    // Relocate any characters that ended up outside bounds or on non-walkable tiles
    for (const ch of this.characters.values()) {
      if (ch.seatId) continue; // seated characters are fine
      if (
        ch.tileCol < 0 ||
        ch.tileCol >= layout.cols ||
        ch.tileRow < 0 ||
        ch.tileRow >= layout.rows
      ) {
        this.relocateCharacterToWalkable(ch);
      }
    }

    // Relocate any pets that ended up outside bounds or on non-walkable tiles
    for (const pet of this.pets) {
      if (
        pet.tileCol < 0 ||
        pet.tileCol >= layout.cols ||
        pet.tileRow < 0 ||
        pet.tileRow >= layout.rows ||
        !isWalkable(pet.tileCol, pet.tileRow, this.tileMap, this.blockedTiles)
      ) {
        if (this.walkableTiles.length > 0) {
          const spawn = this.walkableTiles[Math.floor(Math.random() * this.walkableTiles.length)];
          pet.tileCol = spawn.col;
          pet.tileRow = spawn.row;
          pet.x = spawn.col * TILE_SIZE + TILE_SIZE / 2;
          pet.y = spawn.row * TILE_SIZE + TILE_SIZE / 2;
          pet.path = [];
          pet.moveProgress = 0;
          pet.state = PetState.IDLE;
          pet.frame = 0;
          pet.frameTimer = 0;
          pet.followTargetId = null;
        }
      }
    }

    // Reconcile pets against the layout roster (handles editor add/remove)
    this.rebuildPetsFromLayout(layout);
  }

  /** Move a character to a random walkable tile */
  private relocateCharacterToWalkable(ch: Character): void {
    if (this.walkableTiles.length === 0) return;
    const spawn = this.walkableTiles[Math.floor(Math.random() * this.walkableTiles.length)];
    ch.tileCol = spawn.col;
    ch.tileRow = spawn.row;
    ch.x = spawn.col * TILE_SIZE + TILE_SIZE / 2;
    ch.y = spawn.row * TILE_SIZE + TILE_SIZE / 2;
    ch.path = [];
    ch.moveProgress = 0;
  }

  getLayout(): OfficeLayout {
    return this.layout;
  }

  /** Get the blocked-tile key for a character's own seat, or null */
  private ownSeatKey(ch: Character): string | null {
    if (!ch.seatId) return null;
    const seat = this.seats.get(ch.seatId);
    if (!seat) return null;
    return `${seat.seatCol},${seat.seatRow}`;
  }

  /** Temporarily unblock a character's own seat, run fn, then re-block */
  private withOwnSeatUnblocked<T>(ch: Character, fn: () => T): T {
    const key = this.ownSeatKey(ch);
    if (key) this.blockedTiles.delete(key);
    const result = fn();
    if (key) this.blockedTiles.add(key);
    return result;
  }

  /** Find the area label assigned to a seat's tile, or null. Public for e2e
   *  observability (getAgentSeats hook reads a seated agent's area). */
  seatZone(uid: string): string | null {
    const seat = this.seats.get(uid);
    if (!seat) return null;
    const tiles = this.layout.areaTiles;
    if (!tiles || tiles.length === 0) return null;
    const idx = seat.seatRow * this.layout.cols + seat.seatCol;
    if (idx < 0 || idx >= tiles.length) return null;
    return tiles[idx] ?? null;
  }

  /**
   * Random-pick a seat from a candidate list, biased toward seats that have a
   * PC of their own (see workstations.ts). Returns null when the list is empty.
   */
  private pickFromSeats(seatUids: string[]): string | null {
    if (seatUids.length === 0) return null;
    const pcSeats: string[] = [];
    const otherSeats: string[] = [];
    for (const uid of seatUids) {
      const seat = this.seats.get(uid);
      if (!seat) continue;
      if (this.seatWorkstations.has(uid)) {
        pcSeats.push(uid);
      } else {
        otherSeats.push(uid);
      }
    }
    if (pcSeats.length > 0) return pcSeats[Math.floor(Math.random() * pcSeats.length)];
    if (otherSeats.length > 0) return otherSeats[Math.floor(Math.random() * otherSeats.length)];
    return null;
  }

  /**
   * 3-stage seat picker for top-level agents.
   *
   *   Stage 1: If `directoryName` is given and `areaMappings[directoryName]` lists
   *            Area labels, prefer free seats whose tile is labeled with one
   *            of those areas.
   *   Stage 2: Prefer free seats whose tile has NO area label (unzoned).
   *   Stage 3: Any free seat.
   *
   * Each stage routes through `pickFromSeats` for the PC-bias rule. Returns
   * null only when every seat is already occupied. Passing `undefined`
   * preserves pre-Areas single-stage behavior (skips Stage 1; Stage 2 picks
   * unzoned seats from a layout without `areaTiles`, which is every seat).
   */
  private findFreeSeat(directoryName?: string): string | null {
    const freeSeats: string[] = [];
    for (const [uid, seat] of this.seats) {
      if (!seat.assigned) freeSeats.push(uid);
    }
    if (freeSeats.length === 0) return null;

    const areaLabels = directoryName ? this.areaMappings[directoryName] : undefined;

    // Stage 1 — in-area seats for the Directory's mapped Area labels.
    if (areaLabels && areaLabels.length > 0) {
      const wanted = new Set(areaLabels);
      const inArea = freeSeats.filter((uid) => {
        const label = this.seatZone(uid);
        return label !== null && wanted.has(label);
      });
      const pick = this.pickFromSeats(inArea);
      if (pick) return pick;
    }

    // Stage 2 — unzoned seats (no area label, or layout has no areas at all).
    const unzoned = freeSeats.filter((uid) => this.seatZone(uid) === null);
    const pick2 = this.pickFromSeats(unzoned);
    if (pick2) return pick2;

    // Stage 3 — any free seat.
    return this.pickFromSeats(freeSeats);
  }

  /** The way a lead's sub-agents face: its seat's way (how it sits to work),
   *  or, seatless, its own. Not its walking direction while it wanders, or
   *  its helpers would spin with every step. */
  private helperFacing(lead: Character | undefined): Direction | null {
    if (!lead) return null;
    const seat = lead.seatId ? this.seats.get(lead.seatId) : undefined;
    return seat ? seat.facingDir : lead.dir;
  }

  /** Tiles taken, as `col,row` keys: every character's tile, except
   *  character `except`'s; with `destinations`, the tile each is walking to
   *  too; and `plus`, when given. */
  private takenTiles(opts: { except?: number; destinations?: boolean; plus?: Tile }): Set<string> {
    const taken = new Set<string>();
    if (opts.plus) taken.add(`${opts.plus.col},${opts.plus.row}`);
    for (const ch of this.characters.values()) {
      if (ch.id === opts.except) continue;
      taken.add(`${ch.tileCol},${ch.tileRow}`);
      if (!opts.destinations) continue;
      const end = ch.path[ch.path.length - 1];
      if (end) taken.add(`${end.col},${end.row}`);
    }
    return taken;
  }

  /** The walkable tile not in `taken` with the lowest `score`, or null. The
   *  first one found wins a tie. */
  private closestTile(taken: Set<string>, score: (tile: Tile) => number): Tile | null {
    let best: Tile | null = null;
    let bestScore = Infinity;
    for (const tile of this.walkableTiles) {
      if (taken.has(`${tile.col},${tile.row}`)) continue;
      const d = score(tile);
      if (d < bestScore) {
        best = tile;
        bestScore = d;
      }
    }
    return best;
  }

  /** Closest walkable tile to (col,row) not occupied by another character, or null. */
  private closestFreeWalkableTile(col: number, row: number): Tile | null {
    return this.closestTile(this.takenTiles({}), manhattanFrom({ col, row }));
  }

  /** The free walkable tile closest to `home` (the lead's seat) for helper
   *  `ch`: not `home` itself, and not one another character stands on or is
   *  walking to. */
  private helperSpot(ch: Character, home: Tile): Tile | null {
    return this.closestTile(
      this.takenTiles({ except: ch.id, destinations: true, plus: home }),
      ringsAround(home),
    );
  }

  addAgent(
    id: number,
    preferredPalette?: number,
    preferredRepeat?: number,
    preferredSeatId?: string,
    skipSpawnEffect?: boolean,
    directoryName?: string,
    nearAgentId?: number,
  ): void {
    if (this.characters.has(id)) return;

    let palette: number;
    let repeat: number;
    if (preferredPalette !== undefined) {
      palette = preferredPalette;
      repeat = preferredRepeat ?? 0;
    } else {
      // The server gave no look (core chooseLook: a random character, a repeat
      // only once the whole cast is in).
      const worn = [...this.characters.values()].filter((ch) => !ch.isSubagent);
      ({ palette, repeat } = chooseLook({ paletteCount: getLoadedCharacterCount(), worn }));
    }

    // Try preferred seat first, then (for teammates) the seat closest to the
    // anchor agent, then any free seat. anchorTile resolves to the anchor's SEAT
    // (stable from creation) rather than its live tile, so a teammate placed while
    // the lead is still walking to its seat still clusters around the final seat.
    const anchor = nearAgentId !== undefined ? this.characters.get(nearAgentId) : undefined;
    const anchorAt = anchorTile(anchor, this.seats);
    let seatId: string | null = null;
    if (preferredSeatId && this.seats.has(preferredSeatId)) {
      const seat = this.seats.get(preferredSeatId)!;
      if (!seat.assigned) {
        seatId = preferredSeatId;
      }
    }
    if (!seatId && anchorAt) {
      seatId = closestFreeSeat(this.seats, anchorAt.col, anchorAt.row);
    }
    if (!seatId) {
      seatId = this.findFreeSeat(directoryName);
    }

    let ch: Character;
    if (seatId) {
      const seat = this.seats.get(seatId)!;
      seat.assigned = true;
      ch = createCharacter(id, palette, seatId, seat, repeat);
    } else {
      // No seats — teammates spawn beside their anchor, others at a random walkable tile
      let spawn = anchorAt ? this.closestFreeWalkableTile(anchorAt.col, anchorAt.row) : null;
      if (!spawn) {
        spawn =
          this.walkableTiles.length > 0
            ? this.walkableTiles[Math.floor(Math.random() * this.walkableTiles.length)]
            : { col: 1, row: 1 };
      }
      ch = createCharacter(id, palette, null, null, repeat);
      ch.x = spawn.col * TILE_SIZE + TILE_SIZE / 2;
      ch.y = spawn.row * TILE_SIZE + TILE_SIZE / 2;
      ch.tileCol = spawn.col;
      ch.tileRow = spawn.row;
    }

    if (directoryName) {
      ch.directoryName = directoryName;
    }
    if (!skipSpawnEffect) {
      startMatrixEffect(ch, 'spawn');
    }
    this.characters.set(id, ch);
  }

  /** Every manual pan (mouse, wheel, touch) takes the camera back from character follow. */
  breakCameraFollow(): void {
    this.cameraFollowId = null;
  }

  /** Select an agent's character and have the camera follow it — what a card
   *  tap does to the office. No-op for an agent with no character. */
  selectAndFollow(id: number): void {
    if (!this.characters.has(id)) return;
    this.selectedAgentId = id;
    this.cameraFollowId = id;
  }

  /** The agent that owns `id`'s terminal: a sub-agent's parent, else itself. */
  terminalOwnerOf(id: number): number {
    return this.subagentMeta.get(id)?.parentAgentId ?? id;
  }

  removeAgent(id: number): void {
    const ch = this.characters.get(id);
    if (!ch) return;
    if (ch.matrixEffect === 'despawn') return; // already despawning
    // Give the seat up at once: a departing character holds none, so nothing
    // (a layout rebuild included) can mark it taken again during the effect.
    if (ch.seatId) {
      const seat = this.seats.get(ch.seatId);
      if (seat) seat.assigned = false;
      ch.seatId = null;
    }
    this.forgetSelection(id);
    // Start despawn animation instead of immediate delete
    startMatrixEffect(ch, 'despawn');
    ch.bubbleType = null;
  }

  /** Stop selecting and following a character that is leaving. */
  private forgetSelection(id: number): void {
    if (this.selectedAgentId === id) this.selectedAgentId = null;
    if (this.cameraFollowId === id) this.cameraFollowId = null;
  }

  /** Find seat uid at a given tile position, or null */
  getSeatAtTile(col: number, row: number): string | null {
    for (const [uid, seat] of this.seats) {
      if (seat.seatCol === col && seat.seatRow === row) return uid;
    }
    return null;
  }

  /** Give an agent the server's look and seat (a reconnect's snapshot). The
   *  seat is taken only when it exists and no one else sits there. */
  syncAgent(agentId: number, palette?: number, repeat?: number, seatId?: string): void {
    const ch = this.characters.get(agentId);
    if (!ch) return;
    if (palette !== undefined) {
      ch.palette = palette;
      ch.repeat = repeat ?? 0;
    }
    if (seatId !== undefined && seatId !== ch.seatId) {
      const seat = this.seats.get(seatId);
      if (seat && !seat.assigned) this.reassignSeat(agentId, seatId);
    }
  }

  /** Give an agent a new look (its character moved in the list); its sub-agents wear it too. */
  setAgentLook(agentId: number, palette: number, repeat: number): void {
    for (const ch of this.characters.values()) {
      if (ch.id === agentId || (ch.isSubagent && ch.parentAgentId === agentId)) {
        ch.palette = palette;
        ch.repeat = repeat;
      }
    }
  }

  /** Reassign an agent from their current seat to a new seat */
  reassignSeat(agentId: number, seatId: string): void {
    const ch = this.characters.get(agentId);
    if (!ch) return;
    // Unassign old seat
    if (ch.seatId) {
      const old = this.seats.get(ch.seatId);
      if (old) old.assigned = false;
    }
    // Assign new seat
    const seat = this.seats.get(seatId);
    if (!seat || seat.assigned) return;
    seat.assigned = true;
    ch.seatId = seatId;
    // Pathfind to new seat (unblock own seat tile for this query)
    const path = this.withOwnSeatUnblocked(ch, () =>
      findPath(ch.tileCol, ch.tileRow, seat.seatCol, seat.seatRow, this.tileMap, this.blockedTiles),
    );
    if (path.length > 0) {
      ch.path = path;
      ch.moveProgress = 0;
      ch.state = CharacterState.WALK;
      ch.frame = 0;
      ch.frameTimer = 0;
    } else {
      // Already at seat or no path — sit down
      ch.state = CharacterState.TYPE;
      ch.dir = seat.facingDir;
      ch.frame = 0;
      ch.frameTimer = 0;
      if (!ch.isActive) {
        ch.seatTimer = INACTIVE_SEAT_TIMER_MIN_SEC + Math.random() * INACTIVE_SEAT_TIMER_RANGE_SEC;
      }
    }
  }

  /**
   * Move a just-linked teammate to the free seat closest to its lead, so teams
   * cluster. Only moves when that seat is strictly closer than the teammate's
   * current one — a teammate created as a plain external agent (seated by an
   * arbitrary findFreeSeat) and tagged as a teammate only after tag discovery
   * would otherwise keep its arbitrary seat, unlike an inline teammate seated
   * next to the lead at creation.
   */
  private reseatNextToLead(teammateId: number, leadId: number): void {
    const teammate = this.characters.get(teammateId);
    const lead = this.characters.get(leadId);
    if (!teammate || !lead) return;
    const anchorAt = anchorTile(lead, this.seats);
    if (!anchorAt) return;
    const target = closestFreeSeat(this.seats, anchorAt.col, anchorAt.row);
    if (!target || target === teammate.seatId) return;
    const targetSeat = this.seats.get(target)!;
    const targetDist =
      Math.abs(targetSeat.seatCol - anchorAt.col) + Math.abs(targetSeat.seatRow - anchorAt.row);
    const currentSeat = teammate.seatId ? this.seats.get(teammate.seatId) : undefined;
    const currentDist = currentSeat
      ? Math.abs(currentSeat.seatCol - anchorAt.col) + Math.abs(currentSeat.seatRow - anchorAt.row)
      : Infinity;
    if (targetDist < currentDist) {
      this.reassignSeat(teammateId, target);
    }
  }

  /** Send an agent back to their currently assigned seat */
  sendToSeat(agentId: number): void {
    const ch = this.characters.get(agentId);
    if (!ch || !ch.seatId) return;
    const seat = this.seats.get(ch.seatId);
    if (!seat) return;
    const path = this.withOwnSeatUnblocked(ch, () =>
      findPath(ch.tileCol, ch.tileRow, seat.seatCol, seat.seatRow, this.tileMap, this.blockedTiles),
    );
    if (path.length > 0) {
      ch.path = path;
      ch.moveProgress = 0;
      ch.state = CharacterState.WALK;
      ch.frame = 0;
      ch.frameTimer = 0;
    } else {
      // Already at seat — sit down
      ch.state = CharacterState.TYPE;
      ch.dir = seat.facingDir;
      ch.frame = 0;
      ch.frameTimer = 0;
      if (!ch.isActive) {
        ch.seatTimer = INACTIVE_SEAT_TIMER_MIN_SEC + Math.random() * INACTIVE_SEAT_TIMER_RANGE_SEC;
      }
    }
  }

  /** Walk an agent to an arbitrary walkable tile (right-click command) */
  walkToTile(agentId: number, col: number, row: number): boolean {
    const ch = this.characters.get(agentId);
    if (!ch || ch.isSubagent) return false;
    if (!isWalkable(col, row, this.tileMap, this.blockedTiles)) {
      // Also allow walking to own seat tile (blocked for others but not self)
      const key = this.ownSeatKey(ch);
      if (!key || key !== `${col},${row}`) return false;
    }
    const path = this.withOwnSeatUnblocked(ch, () =>
      findPath(ch.tileCol, ch.tileRow, col, row, this.tileMap, this.blockedTiles),
    );
    if (path.length === 0) return false;
    ch.path = path;
    ch.moveProgress = 0;
    ch.state = CharacterState.WALK;
    ch.frame = 0;
    ch.frameTimer = 0;
    return true;
  }

  /** Create a sub-agent character with the parent's palette. Returns the sub-agent ID. */
  addSubagent(parentAgentId: number, parentToolId: string): number {
    const key = `${parentAgentId}:${parentToolId}`;
    if (this.subagentIdMap.has(key)) return this.subagentIdMap.get(key)!;

    const id = this.nextSubagentId--;
    const parentCh = this.characters.get(parentAgentId);
    const palette = parentCh ? parentCh.palette : 0;
    const repeat = parentCh ? parentCh.repeat : 0;

    // Spawn on the free walkable tile closest to the parent's seat (or to the
    // parent, when it has none) — where the helper will stay.
    const home = anchorTile(parentCh, this.seats) ?? { col: 0, row: 0 };
    let spawn = home;
    if (this.walkableTiles.length > 0) {
      spawn =
        this.closestTile(this.takenTiles({ plus: home }), ringsAround(home)) ??
        this.walkableTiles[0];
    }

    const ch = createCharacter(id, palette, null, null, repeat);
    ch.x = spawn.col * TILE_SIZE + TILE_SIZE / 2;
    ch.y = spawn.row * TILE_SIZE + TILE_SIZE / 2;
    ch.tileCol = spawn.col;
    ch.tileRow = spawn.row;
    // Face the same direction as the parent agent
    ch.dir = this.helperFacing(parentCh) ?? ch.dir;
    ch.isSubagent = true;
    ch.parentAgentId = parentAgentId;
    const spot = this.resyncSubagentSpots.get(key);
    if (spot) {
      // Re-created by a resync replay: it never left, so no spawn effect.
      this.resyncSubagentSpots.delete(key);
      Object.assign(ch, spot);
    } else {
      startMatrixEffect(ch, 'spawn');
    }
    this.characters.set(id, ch);

    this.subagentIdMap.set(key, id);
    this.subagentMeta.set(id, { parentAgentId, parentToolId });
    return id;
  }

  /** Remove a specific sub-agent character and free its seat */
  removeSubagent(parentAgentId: number, parentToolId: string): void {
    const key = `${parentAgentId}:${parentToolId}`;
    const id = this.subagentIdMap.get(key);
    if (id === undefined) return;

    const ch = this.characters.get(id);
    if (ch) {
      if (ch.matrixEffect === 'despawn') {
        // Already despawning — just clean up maps
        this.subagentIdMap.delete(key);
        this.subagentMeta.delete(id);
        return;
      }
      if (ch.seatId) {
        const seat = this.seats.get(ch.seatId);
        if (seat) seat.assigned = false;
      }
      // Start despawn animation — keep character in map for rendering
      startMatrixEffect(ch, 'despawn');
      ch.bubbleType = null;
    }
    // Clean up tracking maps immediately so keys don't collide
    this.subagentIdMap.delete(key);
    this.subagentMeta.delete(id);
    this.forgetSelection(id);
  }

  /**
   * Drop every sub-agent at once, without despawn effects, ahead of a resync
   * snapshot. The snapshot replays the spawns that are still live, and each
   * comes back on the spot it left (see addSubagent); the rest were missed
   * clears and don't return.
   */
  detachSubagentsForResync(): void {
    this.resyncSubagentSpots.clear();
    for (const [key, id] of this.subagentIdMap) {
      const ch = this.characters.get(id);
      if (ch && ch.matrixEffect !== 'despawn') {
        const { x, y, tileCol, tileRow, dir } = ch;
        this.resyncSubagentSpots.set(key, { x, y, tileCol, tileRow, dir });
      }
      if (ch?.seatId) {
        const seat = this.seats.get(ch.seatId);
        if (seat) seat.assigned = false;
      }
      this.characters.delete(id);
      this.forgetSelection(id);
    }
    this.subagentIdMap.clear();
    this.subagentMeta.clear();
  }

  /** Remove all sub-agents belonging to a parent agent */
  removeAllSubagents(parentAgentId: number): void {
    const toRemove: string[] = [];
    for (const [key, id] of this.subagentIdMap) {
      const meta = this.subagentMeta.get(id);
      if (meta && meta.parentAgentId === parentAgentId) {
        const ch = this.characters.get(id);
        if (ch) {
          if (ch.matrixEffect === 'despawn') {
            // Already despawning — just clean up maps
            this.subagentMeta.delete(id);
            toRemove.push(key);
            continue;
          }
          if (ch.seatId) {
            const seat = this.seats.get(ch.seatId);
            if (seat) seat.assigned = false;
          }
          // Start despawn animation
          startMatrixEffect(ch, 'despawn');
          ch.bubbleType = null;
        }
        this.subagentMeta.delete(id);
        this.forgetSelection(id);
        toRemove.push(key);
      }
    }
    for (const key of toRemove) {
      this.subagentIdMap.delete(key);
    }
  }

  /** Look up the sub-agent character ID for a given parent+toolId, or null */
  getSubagentId(parentAgentId: number, parentToolId: string): number | null {
    return this.subagentIdMap.get(`${parentAgentId}:${parentToolId}`) ?? null;
  }

  setAgentActive(id: number, active: boolean): void {
    const ch = this.characters.get(id);
    if (ch) {
      const turnEnded = !active && ch.isActive;
      ch.isActive = active;
      // Only a turn that just ended stands the agent up: one already at rest
      // (restored, or told again on a reconnect) keeps resting.
      if (turnEnded) {
        // Sentinel -1: signals turn just ended, skip next seat rest timer.
        // Prevents the WALK handler from setting a 2-4 min rest on arrival.
        ch.seatTimer = -1;
        ch.path = [];
        ch.moveProgress = 0;
      }
      this.rebuildFurnitureInstances();
    }
  }

  /** The turn just ended on a failed command: hold its head for a while. False = not (any more). */
  setTurnFailed(id: number, hasFailed: boolean): void {
    const ch = this.characters.get(id);
    if (ch) ch.turnFailedSec = hasFailed ? TURN_FAILED_POSE_SEC : 0;
  }

  /** Play a small idle motion once; returns whether it started (canPlayMotion says who may). */
  playMotion(id: number, kind: MotionKind): boolean {
    const ch = this.characters.get(id);
    if (!ch || this.isPoseless || areLightsOff() || !canPlayMotion(ch)) return false;
    ch.motion = { kind, elapsedSec: 0 };
    return true;
  }

  /** What the skits need to know about the office right now. */
  private skitStage(): SkitStage {
    return {
      characters: this.characters,
      seats: this.seats,
      seatWorkstations: this.seatWorkstations,
      walkableTiles: this.walkableTiles,
      tileMap: this.tileMap,
      blockedTiles: this.blockedTiles,
      isWaiting: (ch) => this.waitingKind(ch) !== null,
      roll: Math.random,
    };
  }

  private waitingKind(ch: Character): 'question' | 'permission' | null {
    return waitingKindOf({ tools: this.agentTools[ch.id] ?? [], bubbleType: ch.bubbleType });
  }

  /** Keep the skit's next step; when it is over, stop listening for keys too. */
  private setSkit(skit: Skit | null): void {
    this.skit = skit;
    if (skit) return;
    this.stopWatchingTyping?.();
    this.stopWatchingTyping = null;
  }

  /** The skit being played, or null. */
  get playingSkit(): SkitKind | null {
    return this.skit?.kind ?? null;
  }

  /** Start a skit; returns whether it started (nobody free, nowhere to stand, lights off… → false). */
  startSkit(kind: SkitKind): boolean {
    if (this.skit || this.isPoseless || areLightsOff()) return false;
    const skit = castSkit(kind, this.skitStage());
    this.setSkit(skit);
    if (skit?.kind === 'busy') {
      const stops = skit.members.map(({ id }) =>
        onTypingKey({ agentId: id, listener: () => this.catchSkit(id) }),
      );
      this.stopWatchingTyping = () => stops.forEach((stop) => stop());
    }
    return skit !== null;
  }

  /** The user is looking at this agent (its terminal came up, or they type in it): if it is
   *  pretending to work, both of them jump and dash back to their seats. */
  catchSkit(id: number): void {
    if (this.skit) this.skit = catchSkit(this.skit, { stage: this.skitStage(), id });
  }

  /** Break the skit off quietly. */
  stopSkit(): void {
    if (!this.skit) return;
    endSkit(this.skit, this.skitStage());
    this.setSkit(null);
  }

  private updateSkit(dt: number): void {
    if (!this.skit) return;
    if (this.isPoseless || areLightsOff()) this.stopSkit();
    else this.setSkit(stepSkit(this.skit, { stage: this.skitStage(), dt }));
  }

  /** One agent hands work to another: a paper plane flies over. False = not shown. */
  throwPlane(fromId: number, toId: number): boolean {
    const from = this.characters.get(fromId);
    if (!from || !this.characters.has(toId) || fromId === toId) return false;
    if (this.isPoseless || areLightsOff()) return false;
    this.planes.push({ from: { x: from.x, y: from.y }, toId, elapsedSec: 0 });
    return true;
  }

  /** A cat walks in and lies down on the keyboard of someone busy. False = none is. */
  sendCat(): boolean {
    if (this.cat || this.isPoseless || areLightsOff()) return false;
    const stage = this.skitStage();
    const busy = [...this.characters.values()].filter((ch) => isBusyAtDesk(stage, ch));
    const sitter = busy[Math.floor(Math.random() * busy.length)];
    const seat = sitter?.seatId ? this.seats.get(sitter.seatId) : undefined;
    if (!seat) return false;
    const ahead = {
      [Direction.UP]: { col: 0, row: -1 },
      [Direction.DOWN]: { col: 0, row: 1 },
      [Direction.LEFT]: { col: -1, row: 0 },
      [Direction.RIGHT]: { col: 1, row: 0 },
    }[seat.facingDir];
    // 趴在桌面上：腳底在那一格的中間
    const spot = {
      x: (seat.seatCol + ahead.col + 0.5) * TILE_SIZE,
      y: (seat.seatRow + ahead.row + 0.5) * TILE_SIZE,
    };
    const mapWidth = this.layout.cols * TILE_SIZE;
    const isNearerLeft = spot.x < mapWidth / 2;
    const door = { x: isNearerLeft ? -TILE_SIZE : mapWidth + TILE_SIZE, y: spot.y };
    this.cat = comeIn({ spot, door });
    return true;
  }

  isCatAt(x: number, y: number): boolean {
    return this.cat !== null && isOnCat(this.cat, { x, y });
  }

  /** Clicked: the cat reluctantly leaves. False = the click was not on it. */
  shooCatAt(x: number, y: number): boolean {
    if (!this.cat || !this.isCatAt(x, y)) return false;
    this.cat = shoo(this.cat);
    return true;
  }

  /** Characters with nothing to do turn their heads toward a point (the thrown ball). */
  watchPoint(x: number, y: number): void {
    if (this.isPoseless || areLightsOff()) return;
    for (const ch of this.characters.values()) {
      if (ch.isActive || ch.act || !canPlayMotion(ch)) continue;
      const dx = x - ch.x;
      const dy = y - ch.y;
      ch.glanceSec = WATCH_HOLD_SEC;
      ch.glanceDir =
        Math.abs(dx) > Math.abs(dy)
          ? dx < 0
            ? Direction.LEFT
            : Direction.RIGHT
          : dy < 0
            ? Direction.UP
            : Direction.DOWN;
    }
  }

  /** A ball lands at (x, y): the office pets run over, each to its own tile nearby. */
  petsNotice(x: number, y: number): void {
    if (this.isPoseless || areLightsOff()) return;
    const goal = { col: Math.floor(x / TILE_SIZE), row: Math.floor((y - 1) / TILE_SIZE) };
    const gapTo = (tile: { col: number; row: number }) =>
      Math.abs(tile.col - goal.col) + Math.abs(tile.row - goal.row);
    // 落點本身留給球，寵物站旁邊
    const near = this.walkableTiles
      .filter((tile) => gapTo(tile) > 0)
      .sort((a, b) => gapTo(a) - gapTo(b));
    this.pets.forEach((pet, index) => {
      const tile = near[index];
      if (tile) sendPet(pet, tile, this.tileMap, this.blockedTiles);
    });
  }

  /** Clicked: a hop (and awake again); several in a row and it runs around. */
  pokePet(id: string): void {
    const pet = this.pets.find((p) => p.id === id);
    if (pet) pokePet(pet);
  }

  /**
   * An office pet touching the ball lying at (x, y): a cat bats it away, a dog picks it up.
   * Sleeping pets don't care.
   */
  petAtBall(x: number, y: number): { id: string; x: number; y: number; isBatting: boolean } | null {
    const pet = this.pets.find(
      (p) => !isAsleep(p) && Math.hypot(p.x - x, p.y - y) <= PET_BALL_REACH_PX,
    );
    return pet
      ? { id: pet.id, x: pet.x, y: pet.y, isBatting: PET_BATTING_NAMES.includes(pet.name) }
      : null;
  }

  /** The dog runs off with what it picked up. */
  petRunsOff(id: string): void {
    const pet = this.pets.find((p) => p.id === id);
    const goal = this.walkableTiles[Math.floor(Math.random() * this.walkableTiles.length)];
    if (pet && goal) sendPet(pet, goal, this.tileMap, this.blockedTiles);
  }

  /** Where a pet is now (to draw what it carries). */
  petPosition(id: string): { x: number; y: number } | null {
    const pet = this.pets.find((p) => p.id === id);
    return pet ? { x: pet.x, y: pet.y } : null;
  }

  /** The ball was brought back: the office pets are happy too. */
  petsCheer(): void {
    if (this.isPoseless || areLightsOff()) return;
    for (const pet of this.pets) {
      pet.bubbleType = 'heart';
      pet.bubbleTimer = WAITING_BUBBLE_DURATION_SEC;
    }
  }

  /** What is drawn over the office besides the characters. */
  overlays(): Overlay[] {
    const planes = this.planes.flatMap((plane) => {
      const to = this.characters.get(plane.toId);
      return to ? [planeOverlay(plane, to)] : [];
    });
    const snores = this.pets.filter(isAsleep).map((pet) => snoreOverlay(pet, this.petClock));
    return [...planes, ...snores, ...(this.cat ? [catOverlay(this.cat)] : [])];
  }

  private updateVisitors(dt: number): void {
    if (this.isPoseless || areLightsOff()) {
      this.planes = [];
      this.cat = null;
      return;
    }
    if (this.cat) this.cat = stepCat(this.cat, dt);
    if (this.planes.length === 0) return;
    const flying = this.planes.map((plane) => ({ ...plane, elapsedSec: plane.elapsedSec + dt }));
    for (const plane of flying.filter(hasLanded)) this.playMotion(plane.toId, 'heart');
    this.planes = flying.filter((plane) => !hasLanded(plane));
  }

  /** Pick a character up with the mouse. False = this one cannot be. */
  liftCharacter(id: number): boolean {
    const ch = this.characters.get(id);
    if (!ch || ch.isSubagent || ch.matrixEffect) return false;
    this.stopSkit();
    // 鏡頭跟著被拎的人會追著游標跑
    if (this.cameraFollowId === id) this.breakCameraFollow();
    Object.assign(ch, {
      isHeld: true,
      motion: null,
      path: [],
      moveProgress: 0,
      state: CharacterState.IDLE,
      dir: Direction.DOWN,
      act: { kind: 'held', elapsedSec: 0, isPointingLeft: false },
    });
    return true;
  }

  /** Move the one being held; x, y are where the pointer is. */
  carryCharacter(id: number, x: number, y: number): void {
    const ch = this.characters.get(id);
    if (!ch?.isHeld) return;
    ch.x = x;
    ch.y = y + CARRY_FEET_BELOW_POINTER_PX;
  }

  /** Put it down on the nearest free floor: dizzy for a moment, then back to its seat. */
  dropCharacter(id: number): void {
    const ch = this.characters.get(id);
    if (!ch?.isHeld) return;
    const tile = this.closestFreeWalkableTile(
      Math.floor(ch.x / TILE_SIZE),
      Math.floor(ch.y / TILE_SIZE),
    ) ?? { col: ch.tileCol, row: ch.tileRow };
    Object.assign(ch, {
      isHeld: false,
      tileCol: tile.col,
      tileRow: tile.row,
      x: tile.col * TILE_SIZE + TILE_SIZE / 2,
      y: tile.row * TILE_SIZE + TILE_SIZE / 2,
      act: { kind: 'dizzy', elapsedSec: 0, isPointingLeft: false },
    });
  }

  /** Stopped by the plan's usage limit; undefined = not (any more). */
  setUsageLimit(id: number, usageLimit: { resetsAt?: number } | undefined): void {
    const ch = this.characters.get(id);
    if (ch) ch.usageLimit = usageLimit;
  }

  /** Start an agent at rest: not working, and seated for a usual rest when it has a chair
   *  (then it gets up and wanders); without one it stands at once. */
  restAgent(id: number): void {
    const ch = this.characters.get(id);
    if (!ch) return;
    ch.isActive = false;
    if (ch.seatId && ch.state === CharacterState.TYPE) restInChair(ch);
    else ch.seatTimer = 0;
    this.rebuildFurnitureInstances();
  }

  /**
   * The PCs whose seat has an agent working at it: active, sitting in that
   * seat and typing. Walking to the seat, resting there between turns, or
   * standing beside it does not count.
   */
  private litWorkstations(): Set<string> {
    const lit = new Set<string>();
    for (const ch of this.characters.values()) {
      // 裝忙的那兩個也會把螢幕打開
      const isPretending = ch.act?.kind === 'point' || ch.act?.kind === 'nod';
      const isWorking = ch.isActive || isPretending;
      if (!isWorking || !ch.seatId || ch.state !== CharacterState.TYPE || ch.matrixEffect) {
        continue;
      }
      const seat = this.seats.get(ch.seatId);
      if (!seat || ch.tileCol !== seat.seatCol || ch.tileRow !== seat.seatRow) continue;
      const pc = this.seatWorkstations.get(ch.seatId);
      if (pc) lit.add(pc);
    }
    return lit;
  }

  /** Rebuild furniture instances with auto-state applied (a working agent's PC turns ON) */
  private rebuildFurnitureInstances(lit = this.litWorkstations()): void {
    this.litPcs = lit;
    if (lit.size === 0) {
      this.furniture = layoutToFurnitureInstances(this.layout.furniture);
      return;
    }

    // Build modified furniture list with auto-state and animation applied
    const animFrame = Math.floor(this.furnitureAnimTimer / FURNITURE_ANIM_INTERVAL_SEC);
    const modifiedFurniture: PlacedFurniture[] = this.layout.furniture.map((item) => {
      if (!lit.has(item.uid)) return item;
      let onType = getOnStateType(item.type);
      if (onType === item.type) return item;
      // Check if the on-state type has animation frames
      const frames = getAnimationFrames(onType);
      if (frames && frames.length > 1) onType = frames[animFrame % frames.length];
      return { ...item, type: onType };
    });

    this.furniture = layoutToFurnitureInstances(modifiedFurniture);
  }

  setAgentTool(id: number, tool: string | null): void {
    const ch = this.characters.get(id);
    if (ch) {
      ch.currentTool = tool;
    }
  }

  showPermissionBubble(id: number): void {
    const ch = this.characters.get(id);
    if (ch) {
      ch.bubbleType = 'permission';
      ch.bubbleTimer = 0;
    }
  }

  clearPermissionBubble(id: number): void {
    const ch = this.characters.get(id);
    if (ch && ch.bubbleType === 'permission') {
      ch.bubbleType = null;
      ch.bubbleTimer = 0;
    }
  }

  showWaitingBubble(id: number, awaitingInput = false): void {
    const ch = this.characters.get(id);
    if (ch) {
      ch.bubbleType = 'waiting';
      ch.waitingAwaitingInput = awaitingInput;
      ch.bubbleTimer = WAITING_BUBBLE_DURATION_SEC;
    }
  }

  /** Dismiss bubble on click — permission: instant, waiting: quick fade */
  dismissBubble(id: number): void {
    const ch = this.characters.get(id);
    if (!ch || !ch.bubbleType) return;
    if (ch.bubbleType === 'permission') {
      ch.bubbleType = null;
      ch.bubbleTimer = 0;
    } else if (ch.bubbleType === 'waiting') {
      // Trigger immediate fade (0.3s remaining)
      ch.bubbleTimer = Math.min(ch.bubbleTimer, DISMISS_BUBBLE_FAST_FADE_SEC);
    }
  }

  // ── Pets ──────────────────────────────────────────────────────

  /**
   * Add a pet to the live runtime. Spawns at a uniformly-random walkable tile.
   * Mirror in `this.layout.pets` so debounced saveLayout serialises the roster.
   * Bounds-checks petType against the loaded sprite count to defend against stale layouts.
   */
  addPet(placedPet: PlacedPet): void {
    // Defensive guards (upstream 5e6c0a0)
    if (
      typeof placedPet.id !== 'string' ||
      placedPet.id.length === 0 ||
      placedPet.id.length > MAX_PET_ID_LENGTH
    ) {
      return;
    }
    if (
      !Number.isInteger(placedPet.petType) ||
      placedPet.petType < 0 ||
      placedPet.petType >= getPetCount()
    ) {
      return;
    }
    if (this.pets.some((p) => p.id === placedPet.id)) return; // de-dupe
    if (this.walkableTiles.length === 0) return; // no spawn space — silently drop

    const spawn = this.walkableTiles[Math.floor(Math.random() * this.walkableTiles.length)];
    const pet = createPet(placedPet.id, placedPet.petType, spawn.col, spawn.row);
    pet.name = getPetName(placedPet.petType);
    this.pets.push(pet);
    this.syncLayoutPets();
  }

  /** Remove a pet by id. Idempotent. */
  removePet(id: string): void {
    const before = this.pets.length;
    this.pets = this.pets.filter((p) => p.id !== id);
    if (this.pets.length !== before) {
      this.syncLayoutPets();
    }
  }

  /** Shallow snapshot for external consumers (renderer, hooks). */
  getPets(): Pet[] {
    return this.pets.slice();
  }

  /** Unique petType values currently placed. Used by the Pets toolbar to mark active rows. */
  getActivePetTypes(): number[] {
    const seen = new Set<number>();
    for (const p of this.pets) seen.add(p.petType);
    return Array.from(seen);
  }

  /**
   * Hit-test pets at a pixel world position. Sorts back-to-front (largest y wins on tie)
   * so the visually-frontmost pet receives the click.
   * Returns the pet id or null.
   */
  getPetAt(worldX: number, worldY: number): string | null {
    const ordered = this.pets.slice().sort((a, b) => b.y - a.y);
    for (const pet of ordered) {
      const left = pet.x - PET_HIT_HALF_WIDTH;
      const right = pet.x + PET_HIT_HALF_WIDTH;
      const top = pet.y - PET_HIT_HEIGHT;
      const bottom = pet.y;
      if (worldX >= left && worldX <= right && worldY >= top && worldY <= bottom) {
        return pet.id;
      }
    }
    return null;
  }

  /** Show the heart bubble on a pet for WAITING_BUBBLE_DURATION_SEC. */
  showPetBubble(petId: string): void {
    const pet = this.pets.find((p) => p.id === petId);
    if (!pet) return;
    pet.bubbleType = 'heart';
    pet.bubbleTimer = WAITING_BUBBLE_DURATION_SEC;
  }

  /** Dismiss the heart bubble on click; collapses timer to a fast fade. */
  dismissPetBubble(petId: string): void {
    const pet = this.pets.find((p) => p.id === petId);
    if (!pet || !pet.bubbleType) return;
    pet.bubbleTimer = Math.min(pet.bubbleTimer, DISMISS_BUBBLE_FAST_FADE_SEC);
  }

  /**
   * Reconcile `this.pets` to match the layout's placed-pet roster.
   * - Pets in layout but not in runtime → spawn via addPet().
   * - Pets in runtime but not in layout → remove.
   * - Pets in both → keep existing runtime state (position, FSM).
   *
   * Called from constructor and rebuildFromLayout. Always runs AFTER walkableTiles
   * is populated.
   */
  private rebuildPetsFromLayout(layout: OfficeLayout): void {
    const placed = layout.pets ?? [];
    const placedIds = new Set(placed.map((p) => p.id));

    // 1. Remove pets no longer in layout
    this.pets = this.pets.filter((p) => placedIds.has(p.id));

    // 2. Add pets that exist in layout but not in runtime
    const existingIds = new Set(this.pets.map((p) => p.id));
    for (const p of placed) {
      if (existingIds.has(p.id)) continue;
      this.addPet(p); // pushes onto this.pets, calls syncLayoutPets()
    }
    // syncLayoutPets() inside addPet keeps this.layout.pets coherent; one final
    // sync handles the removal-only branch where addPet was never called.
    this.syncLayoutPets();
  }

  /**
   * Re-export the current pet roster into `this.layout.pets`. Called only from
   * mutating methods (addPet / removePet / rebuildPetsFromLayout) — NEVER from
   * getLayout(), which runs on every render frame.
   */
  private syncLayoutPets(): void {
    this.layout.pets = this.pets.map((p) => ({ id: p.id, petType: p.petType }));
  }

  setTeamInfo(
    id: number,
    teamName?: string,
    agentName?: string,
    isTeamLead?: boolean,
    leadAgentId?: number,
    teamUsesTmux?: boolean,
  ): void {
    const ch = this.characters.get(id);
    if (!ch) return;
    const wasUnlinked = ch.leadAgentId === undefined;
    ch.teamName = teamName;
    ch.agentName = agentName;
    ch.isTeamLead = isTeamLead;
    ch.leadAgentId = leadAgentId;
    if (teamUsesTmux !== undefined) {
      ch.teamUsesTmux = teamUsesTmux;
    }
    // A teammate is not a headless agent: clicking it focuses its lead's terminal.
    // Adopted sessions are marked headless at creation and only later discovered
    // to be teammates, so drop the mark once the link lands.
    if (leadAgentId !== undefined) {
      ch.isHeadless = false;
    }
    // A teammate discovered only after its plain external session was adopted is
    // linked here, not at creation, so it never went through the seat-next-to-lead
    // path addAgent runs for inline teammates. Cluster it now, once, on first link.
    if (wasUnlinked && leadAgentId !== undefined && !isTeamLead) {
      this.reseatNextToLead(id, leadAgentId);
    }
  }

  /** Mark an agent as headless (adopted, no terminal to focus). */
  setHeadless(id: number, headless: boolean): void {
    const ch = this.characters.get(id);
    if (!ch) return;
    ch.isHeadless = headless;
  }

  setAgentContext(id: number, contextTokens: number, maxContextTokens: number): void {
    const ch = this.characters.get(id);
    if (!ch || contextUsedShare(contextTokens, maxContextTokens) === null) return;
    ch.contextTokens = contextTokens;
    ch.maxContextTokens = maxContextTokens;
    ch.contextReported = true;
  }

  update(dt: number): void {
    // Furniture animation cycling
    const prevFrame = Math.floor(this.furnitureAnimTimer / FURNITURE_ANIM_INTERVAL_SEC);
    this.furnitureAnimTimer += dt;
    const newFrame = Math.floor(this.furnitureAnimTimer / FURNITURE_ANIM_INTERVAL_SEC);
    if (newFrame !== prevFrame) {
      this.rebuildFurnitureInstances();
    }

    this.updateSkit(dt);
    this.updateVisitors(dt);

    const toDelete: number[] = [];
    for (const ch of this.characters.values()) {
      tickBlink(ch, dt, ch.state === CharacterState.TYPE);
      const effect = advanceMatrixEffect(ch, dt);
      if (effect !== 'none') {
        if (effect === 'despawned') toDelete.push(ch.id);
        continue; // skip normal FSM while the effect is (or just was) active
      }

      if (ch.isSubagent) {
        const lead = ch.parentAgentId !== null ? this.characters.get(ch.parentAgentId) : undefined;
        // Helpers gather around the lead's seat, not the lead: an idle lead
        // wanders, and its helpers should not trail it around the office.
        const home = anchorTile(lead, this.seats) ?? null;
        updateHelper(
          ch,
          dt,
          home,
          this.helperFacing(lead),
          () => (home ? this.helperSpot(ch, home) : null),
          this.tileMap,
          this.blockedTiles,
        );
      } else if (ch.act) {
        updateActor(ch, dt);
        if (ch.act.kind === 'dizzy' && ch.act.elapsedSec >= DIZZY_SEC) {
          ch.act = null;
          this.sendToSeat(ch.id);
        }
      } else {
        // Temporarily unblock own seat so character can pathfind to it
        this.withOwnSeatUnblocked(ch, () =>
          updateCharacter(ch, dt, this.walkableTiles, this.seats, this.tileMap, this.blockedTiles),
        );
      }

      tickPose(ch, {
        dt,
        waitingKind: this.waitingKind(ch),
        isPoseless: this.isPoseless,
        isBedtime: areLightsOff(),
        isGestureless: globalThis.document?.documentElement.dataset.paReactions === 'off',
      });

      // Tick bubble timer for waiting bubbles
      if (ch.bubbleType === 'waiting') {
        ch.bubbleTimer -= dt;
        if (ch.bubbleTimer <= 0) {
          ch.bubbleType = null;
          ch.bubbleTimer = 0;
        }
      }
    }
    // Remove characters that finished despawn
    for (const id of toDelete) {
      this.characters.delete(id);
    }

    // A PC turns on when its agent sits down to work, not when the turn starts.
    const lit = this.litWorkstations();
    if (!sameSet(lit, this.litPcs)) this.rebuildFurnitureInstances(lit);

    this.petClock += dt;
    this.petPlay = stepPetPlay(
      this.petPlay,
      {
        pets: this.pets,
        walkableTiles: this.walkableTiles,
        send: (pet, goal) => sendPet(pet, goal, this.tileMap, this.blockedTiles),
        greet: (pet) => this.showPetBubble(pet.id),
      },
      dt,
    );

    // ── Pet FSM ────────────────────────────────────────────────
    for (const pet of this.pets) {
      updatePet(pet, dt, this.walkableTiles, this.characters, this.tileMap, this.blockedTiles);

      // Tick heart bubble timer (mirrors character waiting-bubble pattern)
      if (pet.bubbleType) {
        pet.bubbleTimer -= dt;
        if (pet.bubbleTimer <= 0) {
          pet.bubbleType = null;
          pet.bubbleTimer = 0;
        }
      }
    }
  }

  /** The `saveAgentSeats` payload: palette, hue and seat for every agent worth
   *  restoring. Sub-agents are excluded because they are derived state the
   *  runtime re-materializes. */
  getPersistableSeats(): Record<
    number,
    { palette: number; repeat: number; seatId: string | null }
  > {
    const seats: Record<number, { palette: number; repeat: number; seatId: string | null }> = {};
    for (const ch of this.characters.values()) {
      if (ch.isSubagent) continue;
      seats[ch.id] = { palette: ch.palette, repeat: ch.repeat, seatId: ch.seatId };
    }
    return seats;
  }

  /** Everything the renderer draws. */
  getCharacters(): Character[] {
    return Array.from(this.characters.values());
  }

  /** Get character at pixel position (for hit testing). Returns id or null. */
  getCharacterAt(worldX: number, worldY: number): number | null {
    const chars = Array.from(this.characters.values()).sort((a, b) => b.y - a.y);
    for (const ch of chars) {
      // Skip characters that are despawning
      if (ch.matrixEffect === 'despawn') continue;
      // Character sprite is 16x24, anchored bottom-center
      // Apply sitting offset to match visual position
      const sittingOffset = ch.state === CharacterState.TYPE ? CHARACTER_SITTING_OFFSET_PX : 0;
      const anchorY = ch.y + sittingOffset;
      const left = ch.x - CHARACTER_HIT_HALF_WIDTH;
      const right = ch.x + CHARACTER_HIT_HALF_WIDTH;
      const top = anchorY - CHARACTER_HIT_HEIGHT;
      const bottom = anchorY;
      if (worldX >= left && worldX <= right && worldY >= top && worldY <= bottom) {
        return ch.id;
      }
    }
    return null;
  }
}
