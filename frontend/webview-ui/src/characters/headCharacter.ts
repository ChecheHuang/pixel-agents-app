/**
 * 「只畫頭」的角色：畫家給的頭（已排成 128×96 的部件圖）當成一個自訂的頭髮部件，
 * 戴在現成的身體上，衣服就能用衣櫥換。只有工坊的畫角色面板會用到。
 */

import { CHARACTER_SLOTS } from '../../../core/src/characterProfiles.js';
import { MAX_WARDROBE_ITEMS } from '../../../core/src/wardrobeItems.js';
import type { HeadInput } from '../extensionApi.js';
import { castStore, registerItemArt } from './castStore.js';
import { newItemId } from './items.js';
import { decodeItemPng } from './loadWardrobe.js';
import { newProfile, setColor, setPart } from './profiles.js';
import { CharacterRenderer } from './renderer.js';
import { SHEET_H, SHEET_W } from './sheet.js';
import { layerOf, shownArt } from './slots.js';
import { withItems } from './wardrobe.js';

const MAX_LABEL = 24;
/** 剛收下時穿的；之後在衣櫥隨便換 */
const STARTING_CLOTHES = { top: 'tshirt', pants: 'jeans', shoes: 'sneakers' } as const;

const base64Of = (url: string) => url.slice(url.indexOf(',') + 1);

async function prepare({ url, skinHex, label }: HeadInput) {
  const { renderer } = castStore.getState();
  const hair = renderer?.wardrobe.manifest.parts.hair?.[0];
  const data = await decodeItemPng(base64Of(url));
  if (!renderer || !hair || !data) throw new Error('衣櫥還沒載入好，等一下再試');
  const id = newItemId();
  const name = label.trim().slice(0, MAX_LABEL) || '新角色';
  const item = { id, piece: 'hair' as const, label: name, base: hair.id, png: base64Of(url) };
  const dressed = new CharacterRenderer(withItems(renderer.wardrobe, [{ ...item, data }]));
  const profile = newProfile();
  profile.name = name;
  CHARACTER_SLOTS.filter((slot) => slot in STARTING_CLOTHES).forEach((slot) =>
    setPart(profile, slot, STARTING_CLOTHES[slot as keyof typeof STARTING_CLOTHES]),
  );
  profile.hair = id;
  // 頭就照畫的顏色：不寫的話會套上底稿髮型的預設髮色
  setColor(profile, 'hair', { h: 0, s: 0, b: 0, c: 0 });
  const bodyArt = shownArt(profile, layerOf('body'));
  setColor(profile, 'skin', dressed.hexValue(bodyArt, skinHex, 0));
  return { item, data, profile, renderer: dressed };
}

/** 收下前先看穿上身體的樣子：整張角色圖的 data URL */
export async function previewHeadCharacter(input: HeadInput): Promise<string> {
  const { profile, renderer } = await prepare(input);
  const canvas = document.createElement('canvas');
  canvas.width = SHEET_W;
  canvas.height = SHEET_H;
  const pixels = new ImageData(new Uint8ClampedArray(renderer.sheet(profile)), SHEET_W, SHEET_H);
  canvas.getContext('2d')?.putImageData(pixels, 0, 0);
  return canvas.toDataURL('image/png');
}

/** 收下：加進角色名單。名單有沒儲存的變更時只放進草稿，不替使用者按儲存 */
export async function addHeadCharacter(input: HeadInput): Promise<void> {
  const { item, data, profile } = await prepare(input);
  const { dirty, items, draftItems } = castStore.getState();
  if ((draftItems ?? items).length >= MAX_WARDROBE_ITEMS)
    throw new Error('衣櫥的自訂部件已經滿了，先刪掉幾個');
  registerItemArt(item.id, data);
  if (!castStore.add([{ ...profile, hair: undefined }])) throw new Error('角色名單已經滿了');
  castStore.addItem(item, (draft) => {
    draft.hair = item.id;
  });
  if (!dirty) castStore.save();
}
