/** 在終端機畫面上找 Claude Code 的輸入框，讓打字火焰貼著它上緣燒。 */

/** 提示字元開頭的那一列；舊版外框是 │ > 。 */
const PROMPT_LINE = /^\s*(?:│\s*)?[❯>](?:\s|$)/;
/** 輸入框的上框線；線上可能嵌著標籤，所以只看開頭。 */
const BORDER_LINE = /^\s*[╭─]{3}/;

/**
 * 輸入框上框線在畫面上的第幾列（0 起算），找不到回 null。
 * 由下往上找、而且要求提示列正上方是框線：選單也用 ❯ 標目前選項，但上面沒有框線。
 */
export function findInputBoxRow(lines: readonly string[]): number | null {
  for (let row = lines.length - 1; row > 0; row -= 1) {
    if (PROMPT_LINE.test(lines[row]) && BORDER_LINE.test(lines[row - 1])) return row - 1;
  }
  return null;
}
