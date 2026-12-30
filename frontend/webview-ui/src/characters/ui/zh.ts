/** 角色畫面的中文名稱：資料裡的英文代號不能改（存檔與圖檔用它），只在顯示時換掉。 */
export const DIRECTION_ZH: Record<string, string> = {
  down: '正面',
  up: '背面',
  right: '右側',
  left: '左側',
};

export const ANIM_ZH: Record<string, string> = { walk: '走路', type: '打字', read: '看書' };

/** 配色名稱（wardrobe.json 的 swaps） */
const COLOR_ZH: Record<string, string> = {
  Aviator: '飛行員',
  Black: '黑色',
  Blonde: '金色',
  Dark: '深色',
  Ginger: '薑黃色',
  Gray: '灰色',
  Navy: '深藍',
  Original: '原色',
  Pale: '白皙',
  Pink: '粉紅',
  Red: '紅色',
  'Rose gold': '玫瑰金',
  Silver: '銀色',
  Tan: '小麥色',
  Tortoise: '玳瑁',
  White: '白色',
};

export const colorZh = (name: string): string => COLOR_ZH[name] ?? name;

/** 內建角色以前存下來的英文名字 */
const NAME_ZH: Record<string, string> = {
  Suit: '西裝',
  Dress: '洋裝',
  Spike: '刺蝟頭',
  Aura: '阿歐拉',
  Tidy: '整齊',
  Bob: '鮑伯',
};

export const nameZh = (name: string | undefined): string => (name && NAME_ZH[name]) || name || '';
