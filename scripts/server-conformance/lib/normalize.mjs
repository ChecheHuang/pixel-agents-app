// 把每次都會變的值換成固定的佔位字，讓同一個情境跑兩次得到一模一樣的 JSON。
// 規則刻意寫成「認得出來才換」：換太多會把真正的行為差異也一起蓋掉。
import crypto from 'node:crypto';

/** 超過這個大小（JSON 字元數）的陣列／物件改記雜湊：角色圖、家具圖動輒幾 MB，逐格比對沒意義，雜湊一樣就代表內容一樣 */
const DIGEST_THRESHOLD_CHARS = 2048;
/** 毫秒時間戳的範圍（約 2017～2049 年）：落在這裡的數字一律當成「現在時間」 */
const EPOCH_MS_MIN = 1.5e12;
const EPOCH_MS_MAX = 2.5e12;
const UUID_PATTERN = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi;
/** hook 事件的工具 id 由 server 用 Date.now() 組成：hook-1734567890123、hook-sub-Explore-1734567890123 */
const HOOK_TOOL_ID_PATTERN = /\bhook-(sub-[A-Za-z0-9_-]+?-)?(\d{12,})\b/g;
/** 依「鍵名」判斷就要換掉的欄位 */
const VOLATILE_KEYS = {
  pid: '<PID>',
  port: '<PORT>',
  uptime: '<UPTIME>',
  startedAt: '<TIME>',
  updatedAt: '<TIME>',
  lastDataAt: '<TIME>',
  receivedAt: '<TIME>',
};
/** agent 的外觀是隨機抽的（paletteAssigner 的 chooseLook），只有數字型的才換（角色設定裡的 palette 是字串） */
const RANDOM_LOOK_KEYS = new Set(['palette', 'repeat']);

function escapeRegExp(text) {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

/** Claude 存對話紀錄的資料夾名：路徑裡非英數字元全換成 -（crates/server/src/core/provider.rs） */
export function claudeProjectSlug(absPath) {
  return absPath.replace(/[^a-zA-Z0-9-]/g, '-');
}

/**
 * 建一個情境專用的正規化器。uuid、hook id 依「第一次出現的順序」編號，
 * 所以同一個 id 在整份紀錄裡都對得起來。
 * fixedIds（或之後用 keep()）：測試自己寫死的 session id 等，保持原樣方便閱讀。
 */
export function createNormalizer({ runRoot, fixedIds = [] }) {
  const uuidNames = new Map();
  const hookIdNames = new Map();
  const secrets = new Map(); // 字面值 → 佔位字（token、埠號）
  const fixed = new Set(fixedIds.map((id) => id.toLowerCase()));
  /** 路徑類的取代：家目錄（含 Claude 的資料夾名寫法）先換，最後才換整輪的根目錄 */
  const homeReplacements = [];
  const pathPattern = (text) => new RegExp(escapeRegExp(text), 'gi');
  const rootReplacements = runRoot
    ? [
        [pathPattern(runRoot), '<RUN_ROOT>'],
        [pathPattern(runRoot.replaceAll('\\', '/')), '<RUN_ROOT>'],
        [pathPattern(claudeProjectSlug(runRoot)), '<RUN_ROOT_SLUG>'],
      ]
    : [];

  function normalizeString(text) {
    let out = text;
    for (const [pattern, placeholder] of [...homeReplacements, ...rootReplacements]) {
      out = out.replace(pattern, placeholder);
    }
    for (const [secret, placeholder] of secrets) out = out.replaceAll(secret, placeholder);
    out = out.replace(UUID_PATTERN, (match) => {
      const lower = match.toLowerCase();
      if (fixed.has(lower)) return match;
      if (!uuidNames.has(lower)) uuidNames.set(lower, `<uuid-${uuidNames.size + 1}>`);
      return uuidNames.get(lower);
    });
    out = out.replace(HOOK_TOOL_ID_PATTERN, (match, sub) => {
      if (!hookIdNames.has(match)) hookIdNames.set(match, hookIdNames.size + 1);
      return `hook-${sub ?? ''}<t${hookIdNames.get(match)}>`;
    });
    return out;
  }

  function normalizeValue(value, key) {
    if (Object.hasOwn(VOLATILE_KEYS, key) && (typeof value === 'number' || typeof value === 'string')) return VOLATILE_KEYS[key];
    if (RANDOM_LOOK_KEYS.has(key) && typeof value === 'number') return `<${key}>`;
    // 版本號跟著建置走（編譯時的 PIXEL_AGENTS_VERSION），只比「有沒有給」
    if (key === 'extensionVersion' && typeof value === 'string') return value ? '<version>' : '';
    if (typeof value === 'string') return normalizeString(value);
    if (typeof value === 'number') {
      if (value >= EPOCH_MS_MIN && value <= EPOCH_MS_MAX) return '<epoch-ms>';
      return value;
    }
    if (Array.isArray(value)) return value.map((item) => normalizeValue(item, ''));
    if (value && typeof value === 'object') {
      return Object.fromEntries(
        Object.entries(value).map(([k, v]) => [normalizeString(k), normalizeValue(v, k)]),
      );
    }
    return value;
  }

  return {
    /** 登記一個隔離家目錄：路徑本身與 Claude 的資料夾名寫法都換成 placeholder */
    addHome(home, placeholder = '<HOME>') {
      const slugPlaceholder = placeholder.replace(/>$/, '_SLUG>');
      homeReplacements.push(
        [pathPattern(home), placeholder],
        [pathPattern(home.replaceAll('\\', '/')), placeholder],
        [pathPattern(claudeProjectSlug(home)), slugPlaceholder],
      );
    },
    /** 測試自己寫死的 id（session id 等）：保持原樣，紀錄才讀得懂 */
    keep(...ids) {
      for (const id of ids) fixed.add(id.toLowerCase());
    },
    /** token、埠號這類字面值：出現在任何字串裡都換掉 */
    addSecret(literal, placeholder) {
      if (literal) secrets.set(String(literal), placeholder);
    },
    /** 把整個值正規化，再把太大的部分換成雜湊 */
    apply(value) {
      return digestLarge(normalizeValue(value, ''));
    },
    string: normalizeString,
  };
}

/** 這些欄位裝的是素材資料（像素圖、家具目錄、角色設定），夠大就整塊記雜湊 */
const ASSET_KEYS = new Set(['sprites', 'sets', 'characters', 'pets', 'catalog', 'profiles', 'items', 'layout', 'tiles', 'furniture']);

/** 只由陣列與基本型別組成（像素圖 string[][][]），裡面沒有任何物件 */
function isPlainData(value) {
  if (Array.isArray(value)) return value.every(isPlainData);
  return value === null || typeof value !== 'object';
}

/**
 * 大塊內容換成 { $sha256, $chars }：
 * - 素材欄位（ASSET_KEYS）超過門檻整塊雜湊；
 * - 純資料陣列（像素圖）超過門檻整塊雜湊；
 * - 其他（訊息清單、設定物件）一律保留，才看得出差在哪。
 */
export function digestLarge(value, key = '') {
  if (value === null || typeof value !== 'object') return value;
  const isLarge = () => JSON.stringify(value).length > DIGEST_THRESHOLD_CHARS;
  if ((ASSET_KEYS.has(key) || (Array.isArray(value) && isPlainData(value))) && isLarge()) {
    return digestOf(JSON.stringify(value));
  }
  if (Array.isArray(value)) return value.map((item) => digestLarge(item));
  return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, digestLarge(v, k)]));
}

function digestOf(json) {
  return { $sha256: crypto.createHash('sha256').update(json).digest('hex').slice(0, 16), $chars: json.length };
}
