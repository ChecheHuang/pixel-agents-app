//! PNG → 像素字串陣列：`core/src/assets/pngDecoder.ts`、`characterSheet.ts`、`colorUtils.ts`、`seatedFrame.ts`、
//! `constants.ts`（照搬常數：`PNG_ALPHA_THRESHOLD`、牆／地板／地毯／角色／寵物的格子大小、`MAX_PET_PNG_SIZE`）。
//!
//! 解碼（[`decode_png`]）要跟 Node 版用的 pngjs 得到一樣的 RGBA8，所以 `png` crate 只負責解壓縮與反濾波
//! （`Transformations::IDENTITY`），展開調色盤、透明色（tRNS）、位元深度換算都在這裡照 pngjs 的
//! `format-normaliser.js` 做：
//! - 16 位元 → 8 位元是 `floor(v * 255 / 65535 + 0.5)`（四捨五入），不是取高位元組。
//! - 1／2／4 位元灰階放大成 0..255；調色盤的索引不換算。
//! - 灰階／RGB 的 tRNS 跟「換算前」的原始值比，符合就整個像素變 0（透明）。
//! - 調色盤索引超出調色盤 → 失敗（pngjs 丟 `index N not in palette`）。
//!
//! 失敗的情況也要跟 pngjs 一樣（實測過，見 tests/fixtures/assets 的 floor_11..22）：IDAT 的 CRC 錯、
//! 不認得的關鍵 chunk、沒有 IEND、資料不夠 → 失敗；附屬 chunk 的 CRC 錯、zlib 的 adler32 錯 → pngjs 照讀。
//!
//! 每種素材遇到失敗的後果不同（照 TS）：地板與家具（[`png_to_sprite_data`]）換成全透明、寵物換成全透明的格、
//! 牆與地毯整類不送、角色那一張略過。

use serde_json::{Map, Value};

use super::js;
use crate::core::messages::{CharacterSpriteSet, PetSpriteFrameSet, SpriteData};

// ── 常數（core/src/assets/constants.ts）──────────────────────

/// alpha 小於這個值當透明（`''`）。
pub const PNG_ALPHA_THRESHOLD: u8 = 2;
pub const WALL_PIECE_WIDTH: u32 = 16;
pub const WALL_PIECE_HEIGHT: u32 = 32;
pub const WALL_GRID_COLS: u32 = 4;
pub const WALL_BITMASK_COUNT: u32 = 16;
pub const FLOOR_TILE_SIZE: u32 = 16;
pub const CHARACTER_DIRECTIONS: [&str; 3] = ["down", "up", "right"];
pub const CHAR_FRAME_W: u32 = 16;
pub const CHAR_FRAME_H: u32 = 32;
/// 每個方向一列的格數：walk1-3、type1-2、read1-2、seated。
pub const CHAR_FRAMES_PER_ROW: u32 = 8;
/// 角色圖的總格數（給角色設定的像素修改驗證用，persistence 區塊）。
pub const CHAR_SHEET_FRAMES: u32 = CHAR_FRAMES_PER_ROW * CHARACTER_DIRECTIONS.len() as u32;
/// 每格的像素數（同上）。
pub const CHAR_FRAME_PIXELS: u32 = CHAR_FRAME_W * CHAR_FRAME_H;

pub const PET_FRAME_W_SMALL: u32 = 16;
pub const PET_FRAME_H: u32 = 32;
pub const PET_FRAME_W_LARGE: u32 = 32;
pub const PET_IMAGE_WIDTH: u32 = 96;
pub const PET_IMAGE_HEIGHT: u32 = 96;
pub const PET_WALK_FRAMES_VERT: u32 = 3;
pub const PET_IDLE_FRAMES_VERT: u32 = 3;
pub const PET_WALK_FRAMES_HORIZ: u32 = 3;
/// 寵物 PNG 的檔案大小上限（512 KB）。
pub const MAX_PET_PNG_SIZE: u64 = 512 * 1024;

pub const CARPET_TILE_SIZE: u32 = 16;
pub const CARPET_GRID_COLS: u32 = 4;
pub const CARPET_MARCHING_SQUARES_COUNT: u32 = 16;

// ── 坐姿格（core/src/assets/seatedFrame.ts）──────────────────

/// 坐姿格在一列裡的位置。
pub const SEATED_FRAME: u32 = 7;
/// 打字的兩格（type1、type2）。
const TYPE1: u32 = 3;
const TYPE2: u32 = 4;
/// 有坐姿格之前的角色圖每列 7 格（112 像素寬）。
pub const LEGACY_FRAMES_PER_ROW: u32 = 7;
pub const LEGACY_SHEET_W: u32 = CHAR_FRAME_W * LEGACY_FRAMES_PER_ROW;

const RGBA_CHANNELS: usize = 4;
/// 一張 sprite 最多幾個像素。只用來擋 manifest 寫了離譜的寬高（例如 1e9）：
/// Node 遇到這種值會配置巨大陣列而當掉，這裡改成當作讀取失敗、略過那張。
const MAX_SPRITE_PIXELS: u64 = 4096 * 4096;

// ── 錯誤 ────────────────────────────────────────────────────

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("{0}")]
    Decode(#[from] ::png::DecodingError),
    #[error("index {0} not in palette")]
    PaletteIndex(u8),
    #[error("PNG 的資料格式不對：{0}")]
    Malformed(&'static str),
    /// TS 讀到圖外的像素會得到 undefined，接著在 `rgbaToHex` 丟 TypeError。
    #[error("讀到圖片範圍外的像素（{x}, {y}）")]
    OutOfBounds { x: u64, y: u64 },
    #[error("圖片大小 {width}×{height} 不對（要 {expected_width}×{expected_height}）")]
    UnexpectedSize { width: u32, height: u32, expected_width: u32, expected_height: u32 },
    #[error("sprite 太大（{width}×{height}）")]
    TooLarge { width: u64, height: u64 },
}

// ── 顏色（colorUtils.ts）─────────────────────────────────────

/// 一個像素 → `""`（透明）、`#RRGGBB` 或 `#RRGGBBAA`（大寫），規則照 `rgbaToHex` 與 `PNG_ALPHA_THRESHOLD`。
pub fn pixel_to_hex(rgba: [u8; 4]) -> String {
    let [r, g, b, a] = rgba;
    if a < PNG_ALPHA_THRESHOLD {
        return String::new();
    }
    if a == u8::MAX {
        return format!("#{r:02X}{g:02X}{b:02X}");
    }
    format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
}

// ── 解碼 ────────────────────────────────────────────────────

/// 解碼後的 RGBA8 圖（列優先，每像素 4 位元組）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl DecodedImage {
    pub fn view(&self) -> Rgba<'_> {
        Rgba { width: self.width, height: self.height, pixels: &self.pixels }
    }
}

/// 去掉 IEND 之後多出來的位元組（`sanitizePngBuffer`；Aseprite 有時會在檔尾多寫幾個 0）。
/// 從 `len - 8` 往前找 `IEND` 的型別碼，所以 CRC 被截掉的檔不會在這裡被「修好」。
pub fn sanitize_png_buffer(buf: &[u8]) -> &[u8] {
    const IEND: &[u8; 4] = b"IEND";
    /// 型別碼 4 位元組＋CRC 4 位元組
    const TYPE_AND_CRC: usize = 8;
    /// 最前面的 8 位元組是 PNG 簽章，不會是 IEND
    const SIGNATURE_LEN: usize = 8;
    if buf.len() < TYPE_AND_CRC + SIGNATURE_LEN {
        return buf;
    }
    let found = (SIGNATURE_LEN..=buf.len() - TYPE_AND_CRC).rev().find(|&i| &buf[i..i + IEND.len()] == IEND);
    match found {
        Some(i) if buf.len() > i + TYPE_AND_CRC => &buf[..i + TYPE_AND_CRC],
        _ => buf,
    }
}

/// 讀檔內容並解碼成 RGBA8（調色盤、灰階、16 位元都照 pngjs 換成 RGBA8）。
pub fn decode_png(bytes: &[u8]) -> Result<DecodedImage, ImageError> {
    let mut options = ::png::DecodeOptions::default();
    // pngjs 不解析文字與 ICC chunk（壞掉也照讀），這裡也略過，免得 png crate 因為它們拒絕
    options.set_ignore_text_chunk(true);
    options.set_ignore_iccp_chunk(true);
    let mut decoder = ::png::Decoder::new_with_options(std::io::Cursor::new(sanitize_png_buffer(bytes)), options);
    decoder.set_transformations(::png::Transformations::IDENTITY);
    let mut reader = decoder.read_info()?;
    let size = reader.output_buffer_size().ok_or(ImageError::Malformed("圖片太大"))?;
    let mut raw = vec![0u8; size];
    let frame = reader.next_frame(&mut raw)?;
    // 讀到 IEND 為止：pngjs 沒有 IEND、IDAT 後有不認得的關鍵 chunk 都會失敗
    reader.finish()?;
    let info = reader.info();
    let layout = RawLayout {
        width: frame.width,
        height: frame.height,
        line_size: frame.line_size,
        color_type: frame.color_type,
        bit_depth: frame.bit_depth as u8,
    };
    let palette = info.palette.as_deref();
    // png crate 把 8 位元以下的灰階／RGB tRNS 縮成低位元組，pngjs 拿完整的 16 位元值比，所以自己讀原始 chunk
    let trns = raw_chunk(sanitize_png_buffer(bytes), *b"tRNS");
    let pixels = to_rgba8(RawImage { layout, data: &raw, palette, trns })?;
    Ok(DecodedImage { width: frame.width, height: frame.height, pixels })
}

/// 第一個指定型別的 chunk 的資料（只走 chunk 標頭，不驗證；解碼本身已由 png crate 驗證過）。
fn raw_chunk(bytes: &[u8], kind: [u8; 4]) -> Option<&[u8]> {
    /// PNG 簽章長度
    const SIGNATURE_LEN: usize = 8;
    /// 長度 4＋型別 4
    const HEADER_LEN: usize = 8;
    const CRC_LEN: usize = 4;
    let mut at = SIGNATURE_LEN;
    while let Some(header) = bytes.get(at..at + HEADER_LEN) {
        let len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let data_at = at + HEADER_LEN;
        let data = bytes.get(data_at..data_at.checked_add(len)?)?;
        if header[4..] == kind {
            return Some(data);
        }
        at = data_at + len + CRC_LEN;
    }
    None
}

#[derive(Debug, Clone, Copy)]
struct RawLayout {
    width: u32,
    height: u32,
    line_size: usize,
    color_type: ::png::ColorType,
    bit_depth: u8,
}

#[derive(Debug, Clone, Copy)]
struct RawImage<'a> {
    layout: RawLayout,
    data: &'a [u8],
    palette: Option<&'a [u8]>,
    trns: Option<&'a [u8]>,
}

const EIGHT_BITS: u8 = 8;
const SIXTEEN_BITS: u8 = 16;

/// 一列裡第 `index` 個樣本（依位元深度拆）。
fn sample_at(row: &[u8], index: usize, bit_depth: u8) -> u16 {
    match bit_depth {
        SIXTEEN_BITS => u16::from_be_bytes([row[index * 2], row[index * 2 + 1]]),
        EIGHT_BITS => u16::from(row[index]),
        depth => {
            let depth = usize::from(depth);
            let bit = index * depth;
            let byte = row[bit / 8];
            let shift = 8 - depth - bit % 8;
            let mask = (1u16 << depth) - 1;
            (u16::from(byte) >> shift) & mask
        }
    }
}

/// pngjs 的 `scaleDepth`：`floor(v * 255 / max + 0.5)`，用整數算（2v·255 + max）÷ 2max 得到一樣的結果。
fn scale_sample(value: u16, bit_depth: u8) -> u8 {
    if bit_depth == EIGHT_BITS {
        // 8 位元的樣本本來就在 0..=255
        return value as u8;
    }
    let max = (1u64 << bit_depth) - 1;
    let scaled = (2 * u64::from(value) * 255 + max) / (2 * max);
    // value ≤ max，所以 scaled ≤ 255
    scaled as u8
}

fn to_rgba8(image: RawImage<'_>) -> Result<Vec<u8>, ImageError> {
    use ::png::ColorType;
    let RawLayout { width, height, line_size, color_type, bit_depth } = image.layout;
    let max = if bit_depth == SIXTEEN_BITS { u16::MAX } else { (1u16 << bit_depth) - 1 };
    // tRNS：灰階 2 位元組、RGB 6 位元組（都是大端 16 位元）；調色盤是每個索引的 alpha
    let trans_color: Option<Vec<u16>> = match color_type {
        ColorType::Grayscale | ColorType::Rgb => image
            .trns
            .map(|t| t.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect()),
        _ => None,
    };
    let rows = (0..height as usize).map(|y| image.data.get(y * line_size..(y + 1) * line_size));
    let mut out = Vec::with_capacity(width as usize * height as usize * RGBA_CHANNELS);
    for row in rows {
        let row = row.ok_or(ImageError::Malformed("影像資料不夠"))?;
        for x in 0..width as usize {
            let raw: [u16; 4] = match color_type {
                ColorType::Grayscale => {
                    let g = sample_at(row, x, bit_depth);
                    [g, g, g, max]
                }
                ColorType::GrayscaleAlpha => {
                    let g = sample_at(row, x * 2, bit_depth);
                    [g, g, g, sample_at(row, x * 2 + 1, bit_depth)]
                }
                ColorType::Rgb => [
                    sample_at(row, x * 3, bit_depth),
                    sample_at(row, x * 3 + 1, bit_depth),
                    sample_at(row, x * 3 + 2, bit_depth),
                    max,
                ],
                ColorType::Rgba => [
                    sample_at(row, x * 4, bit_depth),
                    sample_at(row, x * 4 + 1, bit_depth),
                    sample_at(row, x * 4 + 2, bit_depth),
                    sample_at(row, x * 4 + 3, bit_depth),
                ],
                ColorType::Indexed => {
                    // 調色盤不換算位元深度（pngjs 的 dePalette 走另一條路）
                    out.extend_from_slice(&palette_color(image, sample_at(row, x, bit_depth))?);
                    continue;
                }
            };
            let is_transparent = trans_color.as_deref().is_some_and(|t| match t {
                [g] => *g == raw[0],
                [r, g, b, ..] => *r == raw[0] && *g == raw[1] && *b == raw[2],
                _ => false,
            });
            let raw = if is_transparent { [0; 4] } else { raw };
            out.extend(raw.iter().map(|v| scale_sample(*v, bit_depth)));
        }
    }
    Ok(out)
}

fn palette_color(image: RawImage<'_>, index: u16) -> Result<[u8; 4], ImageError> {
    // 調色盤圖最多 8 位元，索引放得進 u8
    let index = index as u8;
    let palette = image.palette.ok_or(ImageError::Malformed("缺少調色盤"))?;
    let at = usize::from(index) * 3;
    let rgb = palette.get(at..at + 3).ok_or(ImageError::PaletteIndex(index))?;
    let alpha = image.trns.and_then(|t| t.get(usize::from(index)).copied()).unwrap_or(u8::MAX);
    Ok([rgb[0], rgb[1], rgb[2], alpha])
}

// ── 切圖 ────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy)]
pub struct Rgba<'a> {
    pub width: u32,
    pub height: u32,
    pub pixels: &'a [u8],
}

#[derive(Debug, Clone, Copy)]
pub struct Region {
    pub x: u64,
    pub y: u64,
    pub width: u64,
    pub height: u64,
}

/// 圖的一塊 → sprite（列優先的字串陣列）。
///
/// 照 TS 的索引算法 `((y0 + r) * 圖寬 + x0 + c) * 4`：區塊超出圖的右邊時會讀到下一列（TS 一樣），
/// 超出整張圖的資料才算失敗（TS 在那裡丟 TypeError）。
pub fn sprite_from_region(image: Rgba<'_>, region: Region) -> Result<SpriteData, ImageError> {
    if region.width.saturating_mul(region.height) > MAX_SPRITE_PIXELS {
        return Err(ImageError::TooLarge { width: region.width, height: region.height });
    }
    let stride = u64::from(image.width);
    (0..region.height)
        .map(|r| {
            (0..region.width)
                .map(|c| {
                    let y = region.y + r;
                    let x = region.x + c;
                    let start = (y * stride + x) * RGBA_CHANNELS as u64;
                    usize::try_from(start)
                        .ok()
                        .and_then(|s| image.pixels.get(s..s + RGBA_CHANNELS))
                        .map(|p| pixel_to_hex([p[0], p[1], p[2], p[3]]))
                        .ok_or(ImageError::OutOfBounds { x, y })
                })
                .collect()
        })
        .collect()
}

/// 全透明的 sprite（解碼失敗時的替代品）。
fn empty_sprite(size: SpriteSize) -> SpriteData {
    vec![vec![String::new(); size.width as usize]; size.height as usize]
}

/// manifest 宣告的大小（TS 的迴圈次數：JS 數字比較 `x < width`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpriteSize {
    pub width: u64,
    pub height: u64,
}

impl SpriteSize {
    pub const fn square(side: u32) -> Self {
        Self { width: side as u64, height: side as u64 }
    }
}

/// `pngToSpriteData`：整張圖從左上角切出宣告的大小；任何失敗都換成同樣大小的全透明 sprite 並記 log。
/// 回傳 Err 只有大小離譜（[`MAX_SPRITE_PIXELS`]）時，呼叫端略過這張。
pub fn png_to_sprite_data(bytes: &[u8], size: SpriteSize) -> Result<SpriteData, ImageError> {
    if size.width.saturating_mul(size.height) > MAX_SPRITE_PIXELS {
        return Err(ImageError::TooLarge { width: size.width, height: size.height });
    }
    let decoded = decode_png(bytes).and_then(|image| {
        if u64::from(image.width) != size.width || u64::from(image.height) != size.height {
            eprintln!(
                "[AssetLoader] PNG dimensions mismatch: expected {}×{}, got {}×{}",
                size.width, size.height, image.width, image.height
            );
        }
        sprite_from_region(image.view(), Region { x: 0, y: 0, width: size.width, height: size.height })
    });
    Ok(decoded.unwrap_or_else(|error| {
        eprintln!("[AssetLoader] Failed to parse PNG: {error}");
        empty_sprite(size)
    }))
}

/// 地板（16×16）。
pub fn decode_floor_png(bytes: &[u8]) -> SpriteData {
    // 16×16 不會超過大小上限
    png_to_sprite_data(bytes, SpriteSize::square(FLOOR_TILE_SIZE)).unwrap_or_default()
}

/// 把 4×4 格的圖切成 16 張（第 n 張在第 n%4 欄、第 n/4 列）。牆與地毯共用。
fn grid_pieces(image: Rgba<'_>, piece: SpriteSize) -> Result<Vec<SpriteData>, ImageError> {
    const GRID_COLS: u64 = 4;
    const PIECES: u64 = 16;
    (0..PIECES)
        .map(|n| {
            let region = Region {
                x: (n % GRID_COLS) * piece.width,
                y: (n / GRID_COLS) * piece.height,
                width: piece.width,
                height: piece.height,
            };
            sprite_from_region(image, region)
        })
        .collect()
}

/// 牆（64×128，4×4 格、每格 16×32，第 M 張對應 bitmask M）。失敗由呼叫端決定（TS：整類不送）。
pub fn parse_wall_png(bytes: &[u8]) -> Result<Vec<SpriteData>, ImageError> {
    debug_assert_eq!(WALL_GRID_COLS * WALL_GRID_COLS, WALL_BITMASK_COUNT);
    let image = decode_png(bytes)?;
    grid_pieces(image.view(), SpriteSize { width: u64::from(WALL_PIECE_WIDTH), height: u64::from(WALL_PIECE_HEIGHT) })
}

/// 地毯（64×64，4×4 格、每格 16×16，marching squares 的 16 種情況；第 0 張也要）。
///
/// TS 的 `parseCarpetPng` 沒有先 `sanitizePngBuffer`，檔尾多幾個位元組 pngjs 就整類地毯失敗；
/// 這裡跟其他素材一樣先清掉（刻意修正，見 assets 模組說明）。
pub fn parse_carpet_png(bytes: &[u8]) -> Result<Vec<SpriteData>, ImageError> {
    debug_assert_eq!(CARPET_GRID_COLS * CARPET_GRID_COLS, CARPET_MARCHING_SQUARES_COUNT);
    let image = decode_png(bytes)?;
    grid_pieces(image.view(), SpriteSize::square(CARPET_TILE_SIZE))
}

// ── 角色圖（characterSheet.ts、seatedFrame.ts）──────────────

/// 外部角色 `char_N.png`（128×96；舊的 112×96 補上坐姿格）→ 三個方向各 8 格。
pub fn decode_character_png(bytes: &[u8]) -> Result<CharacterSpriteSet, ImageError> {
    let image = decode_png(bytes)?;
    let (width, pixels) = current_sheet_pixels(image.width, image.pixels);
    sheet_to_direction_sprites(SheetPixels { width, pixels: &pixels })
}

/// `currentSheetPixels`：112 寬的舊圖加寬並補坐姿格，其他照原樣。
pub fn current_sheet_pixels(width: u32, pixels: Vec<u8>) -> (u32, Vec<u8>) {
    if width != LEGACY_SHEET_W {
        return (width, pixels);
    }
    (CHAR_FRAME_W * CHAR_FRAMES_PER_ROW, widen_legacy_sheet(&pixels))
}

#[derive(Debug, Clone, Copy)]
pub struct SheetPixels<'a> {
    pub width: u32,
    pub pixels: &'a [u8],
}

/// `sheetToDirectionSprites`：第 r 列是 `CHARACTER_DIRECTIONS[r]`，每列 8 格、每格 16×32。
pub fn sheet_to_direction_sprites(sheet: SheetPixels<'_>) -> Result<CharacterSpriteSet, ImageError> {
    let image = Rgba { width: sheet.width, height: 0, pixels: sheet.pixels };
    let row_frames = |row: u32| -> Result<Vec<SpriteData>, ImageError> {
        (0..CHAR_FRAMES_PER_ROW)
            .map(|f| {
                let region = Region {
                    x: u64::from(f * CHAR_FRAME_W),
                    y: u64::from(row * CHAR_FRAME_H),
                    width: u64::from(CHAR_FRAME_W),
                    height: u64::from(CHAR_FRAME_H),
                };
                sprite_from_region(image, region)
            })
            .collect()
    };
    // CHARACTER_DIRECTIONS 的順序：down、up、right
    Ok(CharacterSpriteSet { down: row_frames(0)?, up: row_frames(1)?, right: row_frames(2)? })
}

/// 坐姿格第 x 欄要從哪一格打字格抄（`seatedSource`）：側面整格用 type1；正面與背面左半 type2、右半 type1。
pub fn seated_source(row: u32, x: u32) -> u32 {
    if CHARACTER_DIRECTIONS.get(row as usize) == Some(&"right") {
        return TYPE1;
    }
    if x < CHAR_FRAME_W / 2 {
        TYPE2
    } else {
        TYPE1
    }
}

/// [`seated_source`] 的 JS 數字版：像素 key 不一定是整數（NaN 的比較是 false，照 TS 落到 type1）。
fn seated_source_at(row: u32, x: f64) -> u32 {
    if CHARACTER_DIRECTIONS.get(row as usize) == Some(&"right") {
        return TYPE1;
    }
    if x < f64::from(CHAR_FRAME_W / 2) {
        TYPE2
    } else {
        TYPE1
    }
}

/// 從打字格填滿坐姿格（原地修改，`deriveSeatedColumn`）。`width` 要容得下坐姿格。
pub fn derive_seated_column(pixels: &mut [u8], width: u32) {
    let width = width as usize;
    for row in 0..CHARACTER_DIRECTIONS.len() as u32 {
        for y in 0..CHAR_FRAME_H as usize {
            let line = (row as usize * CHAR_FRAME_H as usize + y) * width;
            for x in 0..CHAR_FRAME_W {
                let from = (line + (seated_source(row, x) * CHAR_FRAME_W + x) as usize) * RGBA_CHANNELS;
                let to = (line + (SEATED_FRAME * CHAR_FRAME_W + x) as usize) * RGBA_CHANNELS;
                if to + RGBA_CHANNELS <= pixels.len() {
                    pixels.copy_within(from..from + RGBA_CHANNELS, to);
                }
            }
        }
    }
}

/// 112 寬的舊角色圖 → 128 寬並補上坐姿格（`widenLegacySheet`）。來源比 96 列短時，缺的部分是透明（TS 的 subarray 一樣）。
pub fn widen_legacy_sheet(src: &[u8]) -> Vec<u8> {
    let width = (CHAR_FRAME_W * CHAR_FRAMES_PER_ROW) as usize;
    let height = (CHAR_FRAME_H as usize) * CHARACTER_DIRECTIONS.len();
    let legacy_row = LEGACY_SHEET_W as usize * RGBA_CHANNELS;
    let mut out = vec![0u8; width * height * RGBA_CHANNELS];
    for y in 0..height {
        let start = (y * legacy_row).min(src.len());
        let end = ((y + 1) * legacy_row).min(src.len());
        let row = &src[start..end];
        let to = y * width * RGBA_CHANNELS;
        out[to..to + row.len()].copy_from_slice(row);
    }
    derive_seated_column(&mut out, width as u32);
    out
}

/// 角色設定的像素修改：舊格號（`row * 7 + frame`）換成新格號（`row * 8 + frame`），並照坐姿格的做法從
/// 打字格的修改推出坐姿格的修改（`widenLegacyCells`）。給 persistence 區塊遷移舊角色設定用。
///
/// 輸出的 key 依 JS 物件順序（數字 key 由小到大），跟 TS 的 `JSON.stringify` 結果一樣。
pub fn widen_legacy_cells(cells: &Map<String, Value>) -> Map<String, Value> {
    let rows = CHARACTER_DIRECTIONS.len() as f64;
    let legacy = f64::from(LEGACY_FRAMES_PER_ROW);
    let current = f64::from(CHAR_FRAMES_PER_ROW);
    let mut out: Vec<(String, Value)> = Vec::new();
    let mut put = |key: String, value: Value| match out.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 = value,
        None => out.push((key, value)),
    };
    for (key, pixels) in cells {
        let f = js::to_js_number(Some(&Value::String(key.clone())));
        let row = (f / legacy).floor();
        // 超過舊圖的列：哪裡都沒畫，丟掉（NaN 的比較是 false，所以照 TS 留下來）
        if row >= rows {
            continue;
        }
        put(js::f64_to_js_string(row * current + f % legacy), pixels.clone());
    }
    for row in 0..CHARACTER_DIRECTIONS.len() as u32 {
        let mut seated: Vec<(String, Value)> = Vec::new();
        for source in [TYPE1, TYPE2] {
            let Some(pixels) = cells.get(&(row * LEGACY_FRAMES_PER_ROW + source).to_string()) else { continue };
            // TS 的 `if (!pixels) continue`：null 之類的假值略過；非物件的值 Object.entries 是空的
            let Some(pixels) = pixels.as_object() else { continue };
            for (i, v) in pixels {
                let column = js::to_js_number(Some(&Value::String(i.clone()))) % f64::from(CHAR_FRAME_W);
                if seated_source_at(row, column) == source {
                    match seated.iter_mut().find(|(k, _)| k == i) {
                        Some(slot) => slot.1 = v.clone(),
                        None => seated.push((i.clone(), v.clone())),
                    }
                }
            }
        }
        if !seated.is_empty() {
            let ordered: Map<String, Value> = js::js_key_order(seated).into_iter().collect();
            put((row * CHAR_FRAMES_PER_ROW + SEATED_FRAME).to_string(), Value::Object(ordered));
        }
    }
    js::js_key_order(out).into_iter().collect()
}

// ── 寵物 ────────────────────────────────────────────────────

/// 寵物圖（96×96）：第 0 列 walkDown×3＋idleDown×3（16 寬）、第 1 列 walkUp×3＋idleUp×3、第 2 列 walkRight×3（32 寬）。
/// 大小不對或解碼失敗 → 全透明的格（TS 的安全替代品，壞掉的寵物不會擋住整批送出），並記 log。
pub fn decode_pet_png(bytes: &[u8]) -> PetSpriteFrameSet {
    decode_pet_frames(bytes).unwrap_or_else(|error| {
        eprintln!("[PngDecoder] Failed to parse pet PNG: {error}");
        empty_pet_frames()
    })
}

fn decode_pet_frames(bytes: &[u8]) -> Result<PetSpriteFrameSet, ImageError> {
    let image = decode_png(bytes)?;
    if image.width != PET_IMAGE_WIDTH || image.height != PET_IMAGE_HEIGHT {
        return Err(ImageError::UnexpectedSize {
            width: image.width,
            height: image.height,
            expected_width: PET_IMAGE_WIDTH,
            expected_height: PET_IMAGE_HEIGHT,
        });
    }
    let view = image.view();
    let frames = |FrameRun { first, count, row, width }: FrameRun| -> Result<Vec<SpriteData>, ImageError> {
        (first..first + count)
            .map(|f| {
                let region = Region {
                    x: u64::from(f * width),
                    y: u64::from(row * PET_FRAME_H),
                    width: u64::from(width),
                    height: u64::from(PET_FRAME_H),
                };
                sprite_from_region(view, region)
            })
            .collect()
    };
    let small = |first, row| FrameRun { first, count: PET_WALK_FRAMES_VERT, row, width: PET_FRAME_W_SMALL };
    let idle = |row| FrameRun { first: PET_WALK_FRAMES_VERT, count: PET_IDLE_FRAMES_VERT, row, width: PET_FRAME_W_SMALL };
    Ok(PetSpriteFrameSet {
        walk_down: frames(small(0, 0))?,
        idle_down: frames(idle(0))?,
        walk_up: frames(small(0, 1))?,
        idle_up: frames(idle(1))?,
        walk_right: frames(FrameRun { first: 0, count: PET_WALK_FRAMES_HORIZ, row: 2, width: PET_FRAME_W_LARGE })?,
    })
}

/// 同一列連續幾格。
#[derive(Debug, Clone, Copy)]
struct FrameRun {
    first: u32,
    count: u32,
    row: u32,
    width: u32,
}

fn empty_pet_frames() -> PetSpriteFrameSet {
    let small = SpriteSize { width: u64::from(PET_FRAME_W_SMALL), height: u64::from(PET_FRAME_H) };
    let large = SpriteSize { width: u64::from(PET_FRAME_W_LARGE), height: u64::from(PET_FRAME_H) };
    // TS 寫死三格
    const FRAMES: usize = 3;
    let three = |size| vec![empty_sprite(size); FRAMES];
    PetSpriteFrameSet {
        walk_down: three(small),
        idle_down: three(small),
        walk_up: three(small),
        idle_up: three(small),
        walk_right: three(large),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::png::{BitDepth, ColorType, Encoder};
    use serde_json::json;

    /// 測試用的 PNG 編碼：每個像素給原始樣本值。
    struct TestPng<'a> {
        width: u32,
        height: u32,
        color: ColorType,
        depth: BitDepth,
        samples: &'a [u16],
        palette: Option<Vec<u8>>,
        trns: Option<Vec<u8>>,
    }

    fn encode(spec: TestPng<'_>) -> Vec<u8> {
        let bits = spec.depth as usize;
        let channels = spec.color.samples();
        let row_samples = spec.width as usize * channels;
        let row_bytes = (row_samples * bits).div_ceil(8);
        let mut data = vec![0u8; row_bytes * spec.height as usize];
        for (i, s) in spec.samples.iter().enumerate() {
            let (row, col) = (i / row_samples, i % row_samples);
            let base = row * row_bytes;
            match bits {
                16 => data[base + col * 2..base + col * 2 + 2].copy_from_slice(&s.to_be_bytes()),
                8 => data[base + col] = *s as u8,
                _ => {
                    let bit = col * bits;
                    data[base + bit / 8] |= (*s as u8) << (8 - bits - bit % 8);
                }
            }
        }
        let mut out = Vec::new();
        {
            let mut encoder = Encoder::new(&mut out, spec.width, spec.height);
            encoder.set_color(spec.color);
            encoder.set_depth(spec.depth);
            if let Some(p) = spec.palette {
                encoder.set_palette(p);
            }
            if let Some(t) = spec.trns {
                encoder.set_trns(t);
            }
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&data).unwrap();
        }
        out
    }

    fn one_row(spec: TestPng<'_>) -> Vec<[u8; 4]> {
        let image = decode_png(&encode(spec)).unwrap();
        image.pixels.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect()
    }

    #[test]
    fn hex_follows_rgba_to_hex() {
        assert_eq!(pixel_to_hex([255, 0, 16, 0]), "");
        assert_eq!(pixel_to_hex([255, 0, 16, 1]), "");
        assert_eq!(pixel_to_hex([255, 0, 16, 2]), "#FF001002");
        assert_eq!(pixel_to_hex([171, 205, 239, 254]), "#ABCDEFFE");
        assert_eq!(pixel_to_hex([171, 205, 239, 255]), "#ABCDEF");
    }

    #[test]
    fn rgba8_and_rgb8_decode_as_is() {
        let rgba = one_row(TestPng { width: 2, height: 1, color: ColorType::Rgba, depth: BitDepth::Eight, samples: &[1, 2, 3, 4, 250, 251, 252, 253], palette: None, trns: None });
        assert_eq!(rgba, vec![[1, 2, 3, 4], [250, 251, 252, 253]]);
        let rgb = one_row(TestPng { width: 2, height: 1, color: ColorType::Rgb, depth: BitDepth::Eight, samples: &[1, 2, 3, 9, 8, 7], palette: None, trns: Some(vec![0, 9, 0, 8, 0, 7]) });
        // 符合 tRNS 的像素整個變 0
        assert_eq!(rgb, vec![[1, 2, 3, 255], [0, 0, 0, 0]]);
    }

    #[test]
    fn sixteen_bit_rounds_like_pngjs() {
        // 逐一跟 pngjs 的公式 floor(v*255/65535 + 0.5) 比（v/257 不會剛好落在 .5，所以沒有進位方向的問題）
        let values: [u16; 8] = [0, 128, 129, 0x7F80, 0x80FF, 0x8100, 0xFEFF, 0xFFFF];
        let samples: Vec<u16> = values.iter().flat_map(|v| [*v, *v, *v, *v]).collect();
        let decoded = one_row(TestPng { width: 8, height: 1, color: ColorType::Rgba, depth: BitDepth::Sixteen, samples: &samples, palette: None, trns: None });
        let expected: Vec<[u8; 4]> = values
            .iter()
            .map(|v| {
                let s = (f64::from(*v) * 255.0 / 65535.0 + 0.5).floor() as u8;
                [s; 4]
            })
            .collect();
        assert_eq!(decoded, expected);
        // 跟「取高位元組」不同的例子：0x00FF → 0.99 → 1，高位元組是 0
        let low = one_row(TestPng { width: 1, height: 1, color: ColorType::Grayscale, depth: BitDepth::Sixteen, samples: &[0x00FF], palette: None, trns: None });
        assert_eq!(low, vec![[1, 1, 1, 255]]);
    }

    #[test]
    fn low_bit_grayscale_scales_and_trns_compares_raw_value() {
        let one_bit = one_row(TestPng { width: 3, height: 1, color: ColorType::Grayscale, depth: BitDepth::One, samples: &[0, 1, 1], palette: None, trns: Some(vec![0, 1]) });
        assert_eq!(one_bit, vec![[0, 0, 0, 255], [0, 0, 0, 0], [0, 0, 0, 0]]);
        let four_bit = one_row(TestPng { width: 3, height: 1, color: ColorType::Grayscale, depth: BitDepth::Four, samples: &[0, 7, 15], palette: None, trns: None });
        assert_eq!(four_bit, vec![[0, 0, 0, 255], [119, 119, 119, 255], [255, 255, 255, 255]]);
        // tRNS 的 16 位元值高位元組不是 0：pngjs 跟 8 位元樣本比永遠不相等（png crate 自己會只看低位元組）
        let high = one_row(TestPng { width: 1, height: 1, color: ColorType::Grayscale, depth: BitDepth::Eight, samples: &[5], palette: None, trns: Some(vec![1, 5]) });
        assert_eq!(high, vec![[5, 5, 5, 255]]);
        let two_bit = one_row(TestPng { width: 2, height: 1, color: ColorType::GrayscaleAlpha, depth: BitDepth::Eight, samples: &[10, 20, 30, 0], palette: None, trns: None });
        assert_eq!(two_bit, vec![[10, 10, 10, 20], [30, 30, 30, 0]]);
    }

    #[test]
    fn palette_expands_with_trns_alpha_and_rejects_unknown_index() {
        let palette = vec![10, 20, 30, 40, 50, 60, 70, 80, 90];
        let decoded = one_row(TestPng { width: 3, height: 1, color: ColorType::Indexed, depth: BitDepth::Two, samples: &[0, 1, 2], palette: Some(palette.clone()), trns: Some(vec![0, 128]) });
        assert_eq!(decoded, vec![[10, 20, 30, 0], [40, 50, 60, 128], [70, 80, 90, 255]]);
        let bytes = encode(TestPng { width: 1, height: 1, color: ColorType::Indexed, depth: BitDepth::Eight, samples: &[5], palette: Some(palette), trns: None });
        assert!(matches!(decode_png(&bytes), Err(ImageError::PaletteIndex(5))));
    }

    #[test]
    fn trailing_bytes_after_iend_are_ignored_but_missing_iend_fails() {
        let good = encode(TestPng { width: 1, height: 1, color: ColorType::Rgba, depth: BitDepth::Eight, samples: &[1, 2, 3, 255], palette: None, trns: None });
        let padded = [good.as_slice(), &[0, 0, 0, 0]].concat();
        assert_eq!(sanitize_png_buffer(&padded), good.as_slice());
        assert!(decode_png(&padded).is_ok());
        let without_iend = &good[..good.len() - 12];
        assert!(decode_png(without_iend).is_err());
        assert!(decode_png(&good[..good.len() / 2]).is_err());
        assert!(decode_png(b"not a png").is_err());
    }

    fn checker(width: u32, height: u32) -> Vec<u8> {
        let samples: Vec<u16> = (0..width * height).flat_map(|i| [(i % 256) as u16, (i / 256) as u16, 7, 255]).collect();
        encode(TestPng { width, height, color: ColorType::Rgba, depth: BitDepth::Eight, samples: &samples, palette: None, trns: None })
    }

    #[test]
    fn sprite_falls_back_to_transparent_on_out_of_range_and_wraps_rows_like_ts() {
        // 8×8 的圖要切 16×16：TS 讀到圖外 → 整張換成透明
        let small = png_to_sprite_data(&checker(8, 8), SpriteSize::square(16)).unwrap();
        assert_eq!(small, vec![vec![String::new(); 16]; 16]);
        // 12×24 的圖切 16×16：右邊超出的部分讀到下一列（TS 的索引算法），沒有超出整張圖
        let narrow = png_to_sprite_data(&checker(12, 24), SpriteSize::square(16)).unwrap();
        assert_eq!(narrow[0][12], pixel_to_hex([12, 0, 7, 255]));
        // 第 1 列第 0 欄 = 第 12 個像素，跟第 0 列第 12 欄讀到同一個
        assert_eq!(narrow[1][0], pixel_to_hex([12, 0, 7, 255]));
        assert_eq!(narrow[1][4], pixel_to_hex([16, 0, 7, 255]));
        // 壞檔 → 透明；離譜的大小 → Err
        assert_eq!(png_to_sprite_data(b"junk", SpriteSize { width: 2, height: 1 }).unwrap(), vec![vec![String::new(); 2]]);
        assert!(png_to_sprite_data(b"junk", SpriteSize { width: 1_000_000, height: 1_000_000 }).is_err());
    }

    #[test]
    fn walls_and_carpets_are_cut_into_sixteen_pieces() {
        let wall = parse_wall_png(&checker(64, 128)).unwrap();
        assert_eq!(wall.len(), 16);
        assert_eq!((wall[5].len(), wall[5][0].len()), (32, 16));
        // 第 5 張：第 1 欄、第 1 列 → 左上角像素 (16, 32)
        let index = 32 * 64 + 16;
        assert_eq!(wall[5][0][0], pixel_to_hex([(index % 256) as u8, (index / 256) as u8, 7, 255]));
        let carpet = parse_carpet_png(&checker(64, 64)).unwrap();
        assert_eq!((carpet.len(), carpet[15].len(), carpet[15][0].len()), (16, 16, 16));
        assert!(parse_wall_png(&checker(64, 64)).is_err());
    }

    /// 112×96 的舊角色圖：第 r 列、第 f 格、格內第 x 欄的像素顏色 = (r*50, f*30, x*10)（seatedFrame.test.ts）。
    fn legacy_sheet() -> Vec<u8> {
        let samples: Vec<u16> = (0..96u32)
            .flat_map(|y| (0..LEGACY_SHEET_W).flat_map(move |x| [(y / 32 * 50) as u16, (x / 16 * 30) as u16, (x % 16 * 10) as u16, 255]))
            .collect();
        encode(TestPng { width: LEGACY_SHEET_W, height: 96, color: ColorType::Rgba, depth: BitDepth::Eight, samples: &samples, palette: None, trns: None })
    }

    #[test]
    fn legacy_character_sheet_gets_its_seated_frame_from_the_typing_frames() {
        let hex = |row: u32, frame: u32, x: u32| pixel_to_hex([(row * 50) as u8, (frame * 30) as u8, (x * 10) as u8, 255]);
        let sprites = decode_character_png(&legacy_sheet()).unwrap();
        for (row, frames) in [&sprites.down, &sprites.up, &sprites.right].into_iter().enumerate() {
            let row = row as u32;
            assert_eq!(frames.len(), SEATED_FRAME as usize + 1);
            assert_eq!(frames[5][0][3], hex(row, 5, 3));
            let seated = &frames[SEATED_FRAME as usize][0];
            if row == 2 {
                assert_eq!(seated, &frames[3][0]);
            } else {
                assert_eq!(seated[..8], frames[4][0][..8]);
                assert_eq!(seated[8..], frames[3][0][8..]);
            }
        }
    }

    #[test]
    fn character_sheet_too_small_is_an_error() {
        assert!(decode_character_png(&checker(64, 64)).is_err());
        let full = decode_character_png(&checker(128, 96)).unwrap();
        assert_eq!((full.down.len(), full.right[7].len(), full.right[7][0].len()), (8, 32, 16));
    }

    #[test]
    fn legacy_cells_are_rekeyed_and_seated_cells_derived() {
        // 第 0 列：type1（舊格 3）、type2（舊格 4）；第 2 列（right）：type1 是舊格 17
        let cells = json!({
            "3": { "1": "#111111", "9": "#999999" },
            "4": { "2": "#222222", "10": null },
            "17": { "5": "#555555" },
            "21": { "0": "#000000" },
            "5": { "0": "#AAAAAA" }
        });
        let widened = widen_legacy_cells(cells.as_object().unwrap());
        let expected = json!({
            "3": { "1": "#111111", "9": "#999999" },
            "4": { "2": "#222222", "10": null },
            "5": { "0": "#AAAAAA" },
            // 正面左半（x<8）來自 type2、右半來自 type1
            "7": { "2": "#222222", "9": "#999999" },
            "19": { "5": "#555555" },
            // 側面整格來自 type1
            "23": { "5": "#555555" }
        });
        assert_eq!(serde_json::to_string(&widened).unwrap(), serde_json::to_string(&expected).unwrap());
    }

    #[test]
    fn pet_sheet_is_sliced_and_bad_sizes_become_transparent() {
        let pet = decode_pet_png(&checker(96, 96));
        assert_eq!(pet.walk_down.len(), 3);
        assert_eq!(pet.idle_down[0][0][0], pixel_to_hex([48, 0, 7, 255]));
        let walk_right_first = 64 * 96 + 32;
        assert_eq!(pet.walk_right[1][0][0], pixel_to_hex([(walk_right_first % 256) as u8, (walk_right_first / 256) as u8, 7, 255]));
        assert_eq!(pet.walk_right[0][0].len(), 32);
        let bad = decode_pet_png(&checker(16, 16));
        assert_eq!(bad, empty_pet_frames());
        assert_eq!(bad.walk_right[2][31].len(), 32);
    }
}
