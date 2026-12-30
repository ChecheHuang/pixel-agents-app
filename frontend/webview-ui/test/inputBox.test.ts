import { describe, expect, it } from 'vitest';

import { findInputBoxRow } from '../src/typing/inputBox.js';

describe('findInputBoxRow', () => {
  it('回傳提示列上方框線的位置', () => {
    expect(findInputBoxRow(['回覆內容', '──────', '❯ 打到一半', '──────'])).toBe(1);
  });

  it('認得舊版的圓角外框', () => {
    expect(findInputBoxRow(['╭─────╮', '│ > hi │', '╰─────╯'])).toBe(0);
  });

  it('選單的 ❯ 上面沒有框線，不算輸入框', () => {
    expect(findInputBoxRow(['要用哪一個？', '❯ 1. 第一個', '  2. 第二個'])).toBeNull();
  });

  it('對話裡舊的提示列在上面時，取最下面的', () => {
    expect(findInputBoxRow(['───', '❯ 舊的', '回覆', '───', '❯ '])).toBe(3);
  });
});
