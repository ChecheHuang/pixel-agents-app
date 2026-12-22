// 兩份正規化後的 JSON 逐欄比對，輸出人看得懂的差異（JSONPath 風格）。

const MAX_VALUE_CHARS = 160;

function show(value) {
  if (value === undefined) return '（沒有）';
  const text = JSON.stringify(value);
  return text.length > MAX_VALUE_CHARS ? `${text.slice(0, MAX_VALUE_CHARS)}…` : text;
}

function kind(value) {
  if (value === null) return 'null';
  if (Array.isArray(value)) return 'array';
  return typeof value;
}

/** 回傳差異清單：[{ path, expected, actual }] */
export function diffJson(expected, actual, at = '$') {
  if (kind(expected) !== kind(actual)) return [{ path: at, expected, actual }];
  if (Array.isArray(expected)) {
    // 訊息序列：先比型別序列，差很多時直接給整段型別比較，免得洗版
    const out = [];
    const length = Math.max(expected.length, actual.length);
    for (let i = 0; i < length; i++) out.push(...diffJson(expected[i], actual[i], `${at}[${i}]`));
    return out;
  }
  if (expected && typeof expected === 'object') {
    const keys = [...new Set([...Object.keys(expected), ...Object.keys(actual)])].sort();
    return keys.flatMap((key) => diffJson(expected[key], actual[key], `${at}.${key}`));
  }
  return Object.is(expected, actual) ? [] : [{ path: at, expected, actual }];
}

/** 差異印成文字；超過 limit 筆只列前面 */
export function formatDiff(differences, { limit = 40 } = {}) {
  const lines = differences
    .slice(0, limit)
    .map(({ path, expected, actual }) => `  ${path}\n    golden：${show(expected)}\n    實際  ：${show(actual)}`);
  if (differences.length > limit) lines.push(`  …還有 ${differences.length - limit} 筆差異`);
  return lines.join('\n');
}
