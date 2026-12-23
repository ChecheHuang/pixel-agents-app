/**
 * The character model: which slots a profile has, how their pieces stack into the sheet,
 * which colour each piece takes, and which tab shows what. A piece is defined once, in
 * LAYERS; the colour → piece map, the pixel editor's pieces and the dress-up slots are
 * derived from it and TABS.
 */

import {
  CHARACTER_SLOTS,
  type CharacterPixelEdits,
  type CharacterProfile,
  type CharacterSlot,
  DEFAULT_EYE_ROWS,
  pixId,
} from '../../../core/src/characterProfiles.js';
import { eyeArt, partArt, type Underwear, type Wardrobe } from './wardrobe.js';

/** Profile fields that hold a part id. */
export type SlotKey = CharacterSlot;
const isSlot = (key: string): key is SlotKey =>
  (CHARACTER_SLOTS as readonly string[]).includes(key);

/** A colour a profile can set (`profile.colors[key]`); `tie` = an outfit's tie (the outfit's own colour until set). */
export type ColorKey = 'skin' | 'eyes' | 'lashes' | 'tie' | Exclude<SlotKey, 'body'>;

export interface ColorPicker {
  key: ColorKey;
  label: string;
}

/** Wardrobe tabs, in order. Underwear, beards and accessories live inside other tabs. */
export type TabKey =
  'body' | 'eyes' | 'hair' | 'top' | 'jacket' | 'pants' | 'shoes' | 'full' | 'hat' | 'acc';

export interface TabDef {
  key: TabKey;
  label: string;
  /** Its own colour panels, shown while a part is worn that has art for them (the tie: only outfits with one). */
  pickers: ColorPicker[];
  /** The piece the pixel editor opens on from this tab. */
  piece: string | null;
  /** The underwear it offers (Top: the top, Pants: the bottom): no part shows it, None shows skin. */
  under?: Underwear;
  /** A slot that lives inside this tab, below its own parts (Hair: the beard). */
  inner?: Exclude<SlotKey, 'body'>;
}

export const TABS: readonly TabDef[] = [
  { key: 'body', label: '身體', pickers: [{ key: 'skin', label: '膚色' }], piece: 'body' },
  {
    key: 'eyes',
    label: '眼睛',
    pickers: [
      { key: 'eyes', label: '眼睛' },
      { key: 'lashes', label: '睫毛' },
    ],
    piece: 'whites',
  },
  {
    key: 'hair',
    label: '頭髮',
    pickers: [{ key: 'hair', label: '顏色' }],
    piece: 'hair',
    inner: 'beard',
  },
  {
    key: 'top',
    label: '上衣',
    pickers: [{ key: 'top', label: '顏色' }],
    piece: 'top',
    under: 'utop',
  },
  {
    key: 'jacket',
    label: '外套',
    pickers: [{ key: 'jacket', label: '顏色' }],
    piece: 'jacket',
  },
  {
    key: 'pants',
    label: '褲子',
    pickers: [{ key: 'pants', label: '顏色' }],
    piece: 'pants',
    under: 'under',
  },
  { key: 'shoes', label: '鞋子', pickers: [{ key: 'shoes', label: '顏色' }], piece: 'shoes' },
  {
    key: 'full',
    label: '服裝',
    pickers: [
      { key: 'full', label: '顏色' },
      { key: 'tie', label: '領帶' },
    ],
    piece: 'full',
  },
  { key: 'hat', label: '帽子', pickers: [{ key: 'hat', label: '顏色' }], piece: 'hat' },
  { key: 'acc', label: '配件', pickers: [], piece: null },
];

/** Slots with a tab of their own besides the body: hair and the clothes, each with a category palette. */
export const DRESS_SLOTS = TABS.flatMap((t) => (t.key !== 'body' && isSlot(t.key) ? [t.key] : []));

/** The underwear a tab offers, if any. */
export const underOf = (key: TabKey | SlotKey): Underwear | undefined =>
  TABS.find((t) => t.key === key)?.under;

/** The piece the pixel editor opens on from a tab: its underwear while nothing is worn over it. */
export const tabPiece = (tab: TabDef, p: CharacterProfile): string | null =>
  tab.under && isSlot(tab.key) && !p[tab.key] ? tab.under : tab.piece;

/** The one underwear style. */
export const UNDERWEAR = 'basic';

/** Each body's defaults: the eye shape it has until one is chosen, and whether it starts in the underwear top. */
const BODIES: Record<string, { eyes: string; utop: boolean }> = {
  flat: { eyes: 'plain', utop: false },
  bust: { eyes: 'lashes', utop: true },
};

/** The underwear top a body starts in. */
export const startingUtop = (body: string): string | undefined =>
  BODIES[body]?.utop ? UNDERWEAR : undefined;

/** What every piece of the sheet has: `pix` names it (and its art folder). */
interface LayerBase {
  pix: string;
  /** The colour it takes; the first piece with a colour key owns that colour's colourways. */
  color: ColorKey | null;
  /** Its name in the pixel editor. */
  label: string;
  /** Its place among the pixel editor's pieces (they don't follow draw order). */
  chip: number;
  /** Underwear: drawn only while nothing covers it. */
  when?: Underwear;
  /** In the back view (the up row) this piece goes under that earlier one instead of over it. */
  behind?: string;
  /** Shipped near-gray on every body: its sliders are colorize-only (underwear). */
  neutral?: boolean;
}

/** A piece a slot's part picks (<pix>/<part>.png); the body's own pieces are picked by the body. */
export interface PartLayer extends LayerBase {
  kind: 'part';
  sel: SlotKey;
}

/** A piece of the eyes, drawn from the eye-shape folder (eyes/<shape>/<pix>.png). */
export interface EyeLayer extends LayerBase {
  kind: 'eye';
  /** What its pixel edits are filed under: the eye shape, or the body (the shape's when it is drawn). */
  filedBy: 'shape' | 'body';
  /** Comes in one sheet per eye-row variant (<pix>.<rows>.png). */
  rows?: boolean;
}

/** A piece of the sheet. */
export type LayerDef = PartLayer | EyeLayer;

/** Draw order, bottom to top. */
export const LAYERS: readonly LayerDef[] = [
  { kind: 'part', pix: 'body', sel: 'body', color: 'skin', label: '身體', chip: 0 },
  {
    kind: 'part',
    pix: 'under',
    sel: 'body',
    color: 'under',
    label: '內搭下身',
    chip: 6,
    when: 'under',
    neutral: true,
  },
  {
    kind: 'part',
    pix: 'utop',
    sel: 'body',
    color: 'utop',
    label: '內搭上衣',
    chip: 5,
    when: 'utop',
    neutral: true,
  },
  { kind: 'eye', pix: 'whites', filedBy: 'body', color: null, label: '眼睛', chip: 1 }, // whites and pupils, never recoloured
  { kind: 'eye', pix: 'iris', filedBy: 'body', color: 'eyes', label: '虹膜', chip: 2, rows: true },
  { kind: 'eye', pix: 'lashes', filedBy: 'shape', color: 'lashes', label: '睫毛', chip: 3 },
  { kind: 'part', pix: 'pants', sel: 'pants', color: 'pants', label: '褲子', chip: 10 },
  { kind: 'part', pix: 'top', sel: 'top', color: 'top', label: '上衣', chip: 8 },
  { kind: 'part', pix: 'full', sel: 'full', color: 'full', label: '服裝', chip: 12 },
  { kind: 'part', pix: 'tie', sel: 'full', color: 'tie', label: '領帶', chip: 21 }, // the outfit's tie (tie/<outfit>.png), when it has one
  { kind: 'part', pix: 'jacket', sel: 'jacket', color: 'jacket', label: '外套', chip: 9 }, // over the top or the outfit
  { kind: 'part', pix: 'lanyard', sel: 'lanyard', color: 'lanyard', label: '識別證掛繩', chip: 15 },
  {
    kind: 'part',
    pix: 'necklace',
    sel: 'necklace',
    color: 'necklace',
    label: '項鍊',
    chip: 14,
  },
  { kind: 'part', pix: 'watch', sel: 'watch', color: 'watch', label: '護腕', chip: 19 },
  { kind: 'part', pix: 'shoes', sel: 'shoes', color: 'shoes', label: '鞋子', chip: 11 },
  { kind: 'part', pix: 'hair', sel: 'hair', color: 'hair', label: '頭髮', chip: 7 },
  {
    kind: 'part',
    pix: 'earrings',
    sel: 'earrings',
    color: 'earrings',
    label: '耳環',
    chip: 16,
    behind: 'hair', // over the hair, under it from behind
  },
  { kind: 'part', pix: 'beard', sel: 'beard', color: 'beard', label: '鬍子', chip: 20 }, // over the hair, under sunglasses
  { kind: 'part', pix: 'shades', sel: 'shades', color: 'shades', label: '眼鏡', chip: 17 },
  {
    kind: 'part',
    pix: 'hairshades',
    sel: 'hairshades',
    color: 'hairshades',
    label: '墨鏡架在頭上',
    chip: 18,
  },
  { kind: 'part', pix: 'hat', sel: 'hat', color: 'hat', label: '帽子', chip: 13 },
];

export const layerOf = (pix: string): LayerDef => {
  const layer = LAYERS.find((l) => l.pix === pix);
  if (!layer) throw new Error(`Unknown piece ${pix}`);
  return layer;
};

/** The layer that owns each colour key (the first to take it: skin is the body's). */
const COLOR_LAYER = new Map<ColorKey, LayerDef>();
for (const l of LAYERS) if (l.color && !COLOR_LAYER.has(l.color)) COLOR_LAYER.set(l.color, l);

/** Pieces the pixel editor offers, in chip order. */
export const EDIT_PIECES: readonly LayerDef[] = [...LAYERS].sort((a, b) => a.chip - b.chip);

/** Accessories: each worn or not, each in its own colour. `styles` = one card, its parts picked as styles. */
const ACCESSORY_DEFS = [
  { key: 'necklace', styles: '樣式' },
  { key: 'lanyard' },
  { key: 'earrings' },
  { key: 'shades' },
  { key: 'hairshades', label: '太陽眼鏡架在頭上' }, // the pixel editor's chip is shorter
  { key: 'watch', styles: '手腕' },
] as const satisfies readonly { key: SlotKey; label?: string; styles?: string }[];

export type AccessoryKey = (typeof ACCESSORY_DEFS)[number]['key'];

export interface AccessoryDef {
  key: AccessoryKey;
  label: string;
  styles?: string;
}

export const ACCESSORIES: readonly AccessoryDef[] = ACCESSORY_DEFS.map((d): AccessoryDef => ({
  key: d.key,
  label: 'label' in d ? d.label : layerOf(d.key).label,
  styles: 'styles' in d ? d.styles : undefined,
}));

export interface EyeShape {
  /** Its folder under eyes/. */
  id: string;
  label: string;
  /** Its card's tooltip. */
  title: string;
  /** Its eye pieces are its own drawing: their edits are filed under the shape, not the body. */
  drawn?: boolean;
  /** Reads without the reading glasses. */
  bare?: boolean;
  /** Its blink keeps its own brows: eyes/closed-<id>/lashes.png. */
  blinkLashes?: boolean;
}

export const EYE_SHAPES: readonly EyeShape[] = [
  { id: 'plain', label: '素面', title: '沒有睫毛翹尾的眼睛' },
  { id: 'lashes', label: '睫毛', title: '每隻眼睛外角有一撇睫毛' },
  {
    id: 'lidded',
    label: '半閉',
    title: '厚眼皮半蓋住眼睛',
    drawn: true,
    bare: true,
  },
  {
    id: 'stern',
    label: '嚴肅',
    title: '眉毛壓低在眼睛上方',
    drawn: true,
    bare: true,
    blinkLashes: true,
  },
  {
    id: 'closed',
    label: '閉眼',
    title: '閉眼，用睫毛顏色畫一條眼線',
    drawn: true,
  },
];
const shapeById = (id: string | undefined) => EYE_SHAPES.find((s) => s.id === id);
const CLOSED = shapeById('closed')!;

/** The eye shape a profile wears: its own, or its body's. */
export const eyeShape = (p: CharacterProfile): EyeShape =>
  shapeById(p.eyeShape) ?? shapeById(BODIES[p.body]?.eyes) ?? EYE_SHAPES[0];

/** A profile as the renderer draws it; `blink`: mid-blink, Closed eyes drawn over its own. */
export type RenderProfile = CharacterProfile & { blink?: boolean };

/** Whether a profile blinks: not with its eyes shut, nor reading with bare eyes (the blink would flash the glasses). */
export function canBlink(p: CharacterProfile, reading: boolean): boolean {
  const shape = eyeShape(p);
  return shape !== CLOSED && !(reading && shape.bare);
}

/** The eyes drawn: Closed mid-blink, the profile's own otherwise. */
const shownEyes = (p: RenderProfile): EyeShape => (p.blink ? CLOSED : eyeShape(p));

/** The eye folder a layer draws from: the shown shape's, or a blink's own lashes. */
function eyeFolder(p: RenderProfile, layer: LayerDef): string {
  const own = eyeShape(p);
  if (p.blink && layer.pix === 'lashes' && own.blinkLashes) return `closed-${own.id}`;
  return shownEyes(p).id;
}

/** Every folder under eyes/. */
export const EYE_FOLDERS: readonly string[] = [
  ...EYE_SHAPES.map((s) => s.id),
  ...EYE_SHAPES.filter((s) => s.blinkLashes).map((s) => `closed-${s.id}`),
];

/** The part id a layer's pixel edits are filed under ('<piece>:<id>'). */
function editId(p: RenderProfile, layer: LayerDef): string | undefined {
  if (layer.kind === 'part') return p[layer.sel];
  // lashes by eye shape; whites and iris by body, but by shape for a drawn shape
  const shape = shownEyes(p);
  return layer.filedBy === 'shape' || shape.drawn ? shape.id : p.body;
}

/** The key a piece's pixel edits are filed under ('<piece>:<part id>'). */
export const editKey = (p: RenderProfile, pix: string) => pixId(pix, editId(p, layerOf(pix)) ?? '');

/** A piece's pixel edits on this profile, if any. */
export const editsOf = (p: RenderProfile, pix: string): CharacterPixelEdits | undefined =>
  p.edits?.[editKey(p, pix)];

/** Underwear shows only where nothing is worn over it (jackets don't count). */
export const wornUnder = (p: CharacterProfile): Record<Underwear, boolean> => ({
  utop: !!p.utop && !p.top && !p.full,
  under: !!p.under && !p.pants && !p.full,
});

/** A sheet of wardrobe art: its path, its layer, and the wardrobe part it is (null: eye art). */
export interface Art {
  path: string;
  layer: LayerDef;
  part: string | null;
}

/**
 * The art a layer draws for this profile, worn or not (null: nothing in its slot):
 * a part's '<piece>/<id>', the body's '<piece>/<body>', or its eye art.
 */
function layerArt(p: RenderProfile, layer: LayerDef): Art | null {
  if (layer.kind === 'eye') {
    const rows = layer.rows ? (p.eyeRows ?? DEFAULT_EYE_ROWS) : undefined;
    return { path: eyeArt(eyeFolder(p, layer), layer.pix, rows), layer, part: null };
  }
  const id = p[layer.sel];
  if (!id) return null;
  return { path: partArt(layer.pix, id), layer, part: id };
}

/** The art a layer draws on this profile, or null when it doesn't show (underwear covered). */
export function shownArt(p: RenderProfile, layer: LayerDef): Art | null {
  if (layer.when && !wornUnder(p)[layer.when]) return null;
  return layerArt(p, layer);
}

/** The art a colour key is judged against on this profile (its colourways, palette, shading), if worn. */
export function colorArt(p: RenderProfile, key: ColorKey): Art | null {
  const layer = COLOR_LAYER.get(key);
  if (!layer || (layer.when && !p[layer.when])) return null;
  return layerArt(p, layer);
}

/** The pieces this profile shows (worn, and with art to draw): the ones the pixel editor can edit. */
export const wornPieces = (w: Wardrobe, p: RenderProfile) =>
  EDIT_PIECES.filter((l) => {
    const art = shownArt(p, l);
    return !!art && w.art.has(art.path);
  });
