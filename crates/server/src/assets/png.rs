//! PNG → 像素字串陣列：`core/src/assets/pngDecoder.ts`、`characterSheet.ts`、`colorUtils.ts`、`seatedFrame.ts`、
//! `constants.ts`（照搬常數：`PNG_ALPHA_THRESHOLD`、牆／地板／地毯／角色／寵物的格子大小、`MAX_PET_PNG_SIZE`）。
//! 全部是純函式（輸入是解碼後的 RGBA 位元組），先搬並寫測試，用 dist 裡幾張真的 PNG 跟 Node 的輸出比對。

use crate::core::messages::SpriteData;

/// 一個像素 → `""`（透明）、`#rrggbb` 或 `#rrggbbaa`，規則照 `rgbaToHex` 與 `PNG_ALPHA_THRESHOLD`。
pub fn pixel_to_hex(rgba: [u8; 4]) -> String {
    let _ = rgba;
    todo!("assets 區塊")
}

#[derive(Debug, Clone, Copy)]
pub struct Rgba<'a> {
    pub width: u32,
    pub height: u32,
    pub pixels: &'a [u8],
}

#[derive(Debug, Clone, Copy)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// 圖的一塊 → sprite（列優先的字串陣列）。
pub fn sprite_from_region(image: Rgba<'_>, region: Region) -> SpriteData {
    let _ = (image, region);
    todo!("assets 區塊")
}

/// 讀檔並解碼成 RGBA8（調色盤、灰階、16 位元都轉成 RGBA8）。
pub fn decode_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), ::png::DecodingError> {
    let _ = bytes;
    todo!("assets 區塊")
}
