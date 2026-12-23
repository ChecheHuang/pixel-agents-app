// diff 逐行留言（git.js 的並排 diff）的純計算：留言清單的增刪改，以及把攢好的留言整理成貼給 agent 的一段話。
// 不碰畫面也不呼叫 Tauri，可以直接用 node 測（diff-review.test.js）。掛在 window.__paDiffReview。
//
// 一則留言：{ scope, path, side, no, line, text, version }
// - scope：哪一個 diff（git.js 的 `${kind}:${path}` 或 `${hash}:${path}`），同一個 diff 的同一側同一行只留一則
// - side：'left'＝舊版、'right'＝新版；no：那一側的行號；line：那一行的原文（agent 改過之後行號會位移，靠原文對得回來）
// - version：給 agent 看的版本說明（「未暫存的變更」「commit abc1234」），null＝不寫
(() => {
  const SIDE_LABELS = { left: '舊版', right: '新版' };
  // 引用的那一行太長時截掉：留言是要指出位置，不是要把整行貼回去
  const MAX_QUOTED_LINE = 160;

  const isSameLine = (a, b) => a.scope === b.scope && a.side === b.side && a.no === b.no;

  // 加一則，或改掉同一行原本那則；空白的留言等於刪掉
  const withComment = ({ comments, comment }) => {
    const others = comments.filter((other) => !isSameLine(other, comment));
    const text = comment.text.trim();
    return text ? [...others, { ...comment, text }] : others;
  };

  const withoutComment = ({ comments, target }) => comments.filter((other) => !isSameLine(other, target));

  const commentAt = ({ comments, target }) => comments.find((other) => isSameLine(other, target)) ?? null;

  const quoted = (line) => {
    const flat = line.trim();
    return flat.length > MAX_QUOTED_LINE ? `${flat.slice(0, MAX_QUOTED_LINE)}…` : flat;
  };

  // 同一個檔案的排在一起，檔案內照行號；檔案的先後照第一則留言出現的順序
  const groupedByFile = (comments) => {
    const order = [...new Set(comments.map((comment) => comment.scope))];
    return order.map((scope) => comments.filter((comment) => comment.scope === scope).sort((a, b) => a.no - b.no));
  };

  // 貼給 agent 的文字。沒有留言回傳空字串
  const composeMessage = (comments) => {
    if (comments.length === 0) return '';
    const sections = groupedByFile(comments).map((group) => {
      const [{ path, version }] = group;
      const items = group.map((comment) => `- 第 ${comment.no} 行（${SIDE_LABELS[comment.side]}）\`${quoted(comment.line)}\`\n  ${comment.text.replaceAll('\n', '\n  ')}`);
      return [`${path}${version ? `（${version}）` : ''}`, ...items].join('\n');
    });
    return [`我看了 diff，有 ${comments.length} 則意見：`, ...sections].join('\n\n');
  };

  const api = { withComment, withoutComment, commentAt, composeMessage };
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
    return;
  }
  window.__paDiffReview = api;
})();
