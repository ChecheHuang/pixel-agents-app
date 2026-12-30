// Git 面板（git.js）的樣式。字級、字型、尺寸等常數由 git.js 傳進來，這裡只負責組出 CSS 字串。
// 掛在 window.__paGitStyle.build。顏色盡量用主題變數（--color-*）；自己上色的地方用 --pa-git-* 變數，
// 並在淺色主題（<html data-pa-light="true">，見 theme.js）換一套對比夠的顏色。
(() => {
  const build = ({ TOGGLE_ID, PANEL_ID, MENU_CLASS, MIN_PANE_WIDTH, ROW_HEIGHT, GRAPH_WIDTH_VAR, AUTHOR_WIDTH_VAR, HEADER_HEIGHT, UI_FONT, MONO_FONT }) => `
    /* 終端機右上角的兩顆按鈕（停靠區收起時） */
    #pa-dock-pills { position: fixed; z-index: 50; display: none; gap: 6px; }
    #${TOGGLE_ID}, #pa-files-toggle, #pa-pages-toggle, #pa-shell-toggle, #pa-open-folder {
      height: 26px; padding: 0 10px; cursor: pointer;
      font: 13px system-ui, sans-serif; color: var(--color-text, #ffffffe6); opacity: .75;
      background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a);
    }
    #${TOGGLE_ID}:hover, #pa-files-toggle:hover, #pa-pages-toggle:hover, #pa-shell-toggle:hover, #pa-open-folder:hover { opacity: 1; background: var(--color-panel-hover, #3a3a52); }
    #pa-dock-pills[data-compact="true"] .pa-pill-label { display: none; }
    #pa-dock-pills[data-compact="true"] { gap: 3px; }
    #pa-dock-pills[data-compact="true"] button { padding: 0 4px; }
    /* 目前的模式反白 */
    #pa-dock-pills button[aria-pressed="true"] { opacity: 1; border-color: var(--color-accent-bright, #8b7bff); background: var(--color-panel-hover, #3a3a52); }
    /* 有沒提交的變更或 stash 時，按鈕和「變更」分頁上的小標：橘色，一眼看得到 */
    #${TOGGLE_ID}[data-alert="true"] { opacity: 1; border-color: var(--pa-git-warn); }
    .pa-git-count-badge { margin-left: 6px; min-width: 18px; padding: 0 6px; border-radius: 9px; font-size: 12px; font-weight: 700; line-height: 18px; text-align: center; color: var(--pa-git-warn-text); background: var(--pa-git-warn); }
    .pa-git-stash-badge { margin-left: 6px; font-size: 12px; font-weight: 600; color: var(--pa-git-warn); white-space: nowrap; }
    #${PANEL_ID} {
      position: fixed; z-index: 50; display: none; flex-direction: column; box-sizing: border-box;
      color: var(--color-text, #ffffffe6); font-size: 15px; pointer-events: none;
    }
    /* 頁面有針對全部元素設像素字型，所以要連子元素一起指定，再讓等寬的區塊用更具體的選擇器蓋回去 */
    /* 分隔線的顏色：用文字色混出來，淺色與深色主題都明顯（原本的邊框色太接近底色） */
    #${TOGGLE_ID}, #${PANEL_ID}, #pa-dock-splitter, .${MENU_CLASS} {
      --pa-git-line: color-mix(in srgb, var(--color-text, #ffffffe6) 42%, transparent);
      --pa-git-pill: color-mix(in srgb, var(--color-text, #ffffffe6) 16%, transparent);
      --pa-git-warn: #e5c07b; --pa-git-warn-text: #1e1e2e;
      --pa-git-add: #98c379; --pa-git-del: #e06c75; --pa-git-mod: #e5c07b; --pa-git-info: #61afef;
      --pa-git-add-bg: #98c37933; --pa-git-del-bg: #e06c7533;
    }
    /* 淺色主題：深一點的顏色，淺底上才看得清楚 */
    :root[data-pa-light="true"] #${TOGGLE_ID}, :root[data-pa-light="true"] #${PANEL_ID}, :root[data-pa-light="true"] #pa-dock-splitter, :root[data-pa-light="true"] .${MENU_CLASS} {
      --pa-git-warn: #d9951f; --pa-git-warn-text: #2a1c00;
      --pa-git-add: #2f7d3b; --pa-git-del: #c4352f; --pa-git-mod: #946200; --pa-git-info: #1f5fbf;
      --pa-git-add-bg: #2f7d3b26; --pa-git-del-bg: #c4352f22;
    }
    #${TOGGLE_ID}, #pa-files-toggle, #pa-pages-toggle, #${PANEL_ID}, #${PANEL_ID} * { font-family: ${UI_FONT}; }
    #${PANEL_ID} .pa-git-diff, #${PANEL_ID} .pa-git-diff *, #${PANEL_ID} .pa-git-hash { font-family: ${MONO_FONT}; }
    #${PANEL_ID} button { font: inherit; color: inherit; }
    /* 瀏覽模式（不開 agent）：只有檔案樹與檢視，蓋住整塊、不透明、檢視拉滿高度 */
    #${PANEL_ID} .pa-git-browse-only { display: none; }
    #${PANEL_ID}[data-browse] { pointer-events: auto; background: var(--color-bg, #1e1e2e); }
    #${PANEL_ID}[data-browse] .pa-git-browse-only { display: inline-block; }
    #${PANEL_ID}[data-browse] .pa-git-tab:not([data-tab="files"]), #${PANEL_ID}[data-browse] .pa-git-viewtoggle, #${PANEL_ID}[data-browse] .pa-git-btn[title^="顯示／隱藏終端機"] { display: none; }
    #${PANEL_ID}[data-browse] .pa-git-tab { pointer-events: none; }
    #${PANEL_ID}[data-browse] .pa-git-body > :last-child { height: 100%; }
    #${PANEL_ID} .pa-git-header {
      height: ${HEADER_HEIGHT}px; flex: none; display: flex; align-items: center; gap: 8px; padding: 3px 8px; box-sizing: border-box;
      border-bottom: 2px solid var(--pa-git-line); background: var(--color-bg, #1e1e2e); pointer-events: auto;
    }
    #${PANEL_ID} .pa-git-btn {
      height: 26px; padding: 0 10px; cursor: pointer; white-space: nowrap;
      background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a);
    }
    #${PANEL_ID} .pa-git-btn:hover { background: var(--color-panel-hover, #3a3a52); }
    #${PANEL_ID} .pa-git-tab { height: 26px; padding: 0 12px; cursor: pointer; background: transparent; border: 0; border-bottom: 2px solid transparent; opacity: .7; }
    #${PANEL_ID} .pa-git-tab { display: inline-flex; align-items: center; }
    #${PANEL_ID} .pa-git-tab[aria-selected="true"] { opacity: 1; border-bottom-color: var(--color-accent-bright, #8b7bff); }
    /* 側欄收著：目前的側欄頁籤底線改成虛線（再點一次就展開） */
    #${PANEL_ID}[data-side-collapsed="true"] .pa-git-tab[aria-selected="true"] { border-bottom-style: dashed; opacity: .85; }
    /* 變更側欄：每個 repo 一段。標題列黏在上面，捲動時看得到現在是哪個 repo */
    #${PANEL_ID} .pa-git-section { border-bottom: 1px solid var(--pa-git-line); }
    #${PANEL_ID} .pa-git-section-head {
      position: sticky; top: 0; z-index: 2; display: flex; align-items: center; gap: 6px; min-height: 32px; padding: 2px 6px; box-sizing: border-box;
      cursor: pointer; user-select: none; background: var(--color-panel, #252538);
    }
    #${PANEL_ID} .pa-git-section-head:hover { background: var(--color-panel-hover, #33334a); }
    #${PANEL_ID} .pa-git-section-head:focus-visible { outline: 1px solid var(--color-accent-bright, #8b7bff); outline-offset: -1px; }
    #${PANEL_ID} .pa-git-section-name { flex: 0 1 auto; min-width: 40px; font-weight: 700; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${PANEL_ID} .pa-git-section-branch { flex: 0 2 auto; min-width: 0; color: var(--color-accent-bright, #8b7bff); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${PANEL_ID} .pa-git-section-badges, #${PANEL_ID} .pa-git-section-actions { flex: none; display: flex; align-items: center; gap: 2px; }
    #${PANEL_ID} .pa-git-section[data-open="false"] > .pa-git-commitbox, #${PANEL_ID} .pa-git-section[data-open="false"] > .pa-git-section-list { display: none; }
    #${PANEL_ID} .pa-git-section > .pa-git-notice { padding: 6px 8px 0; }
    #${PANEL_ID} .pa-git-section > .pa-git-notice[hidden] { display: none; }
    #${PANEL_ID} .pa-git-section-list { padding-bottom: 6px; }
    #${PANEL_ID} .pa-git-root {
      flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
      color: var(--color-text-muted, #ffffff80); direction: rtl; text-align: left;
    }
    #${PANEL_ID} .pa-git-body { flex: 1; min-height: 0; display: flex; pointer-events: none; }
    /* 側欄（最左）全高、直線分隔線全高；最右邊的檢視只佔上面一段（高度由停靠區決定），下面空出來給終端機 */
    #${PANEL_ID} .pa-git-body > * { pointer-events: auto; background: var(--color-bg, #1e1e2e); }
    #${PANEL_ID} .pa-git-body > .pa-git-splitter { background: color-mix(in srgb, var(--color-text, #e0e0f0) 30%, transparent); }
    /* 透出背景（ticker.js 的 __paDockBackground）：面板底色改成半透明，後面那張背景圖與天氣看得到，字仍然清楚 */
    :root[data-pa-dock-bg="on"] #${PANEL_ID} .pa-git-header,
    :root[data-pa-dock-bg="on"] #${PANEL_ID} .pa-git-body > *:not(.pa-git-splitter) { background: color-mix(in srgb, var(--color-bg, #1e1e2e) 66%, transparent); }
    /* 側欄收合：左邊的清單與中間的分隔線都藏起來，只剩右邊的檢視 */
    #${PANEL_ID}[data-side-collapsed="true"] .pa-git-body > :not(:last-child) { display: none !important; }
    /* 檢視收合：只藏右邊的檢視（高度由停靠區縮成標題列），左邊的清單與分隔線留著，終端機往上拉；分隔線全高，收著也能左右拖 */
    #${PANEL_ID}[data-view-collapsed="true"] .pa-git-body > .pa-git-editor { display: none !important; }
    #${PANEL_ID} .pa-git-viewtoggle[aria-pressed="true"] { border-color: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-git-body > :last-child { align-self: flex-start; height: var(--pa-view-h, 50%); }
    #${PANEL_ID} .pa-git-left { flex: none; min-width: ${MIN_PANE_WIDTH}px; max-width: calc(100% - ${MIN_PANE_WIDTH}px); display: flex; flex-direction: column; }
    /* 提交訊息＋提交按鈕（像 VS Code 的原始檔控制） */
    #${PANEL_ID} .pa-git-commitbox { flex: none; padding: 8px; display: flex; flex-direction: column; gap: 6px; }
    #${PANEL_ID} .pa-git-message {
      width: 100%; box-sizing: border-box; resize: vertical; min-height: 34px; padding: 4px 8px; font: inherit; font-size: 14px;
      background: var(--color-bg-dark, #181828); color: var(--color-text, #ffffffe6);
      border: 1px solid var(--color-border, #4a4a6a); outline: none;
    }
    #${PANEL_ID} .pa-git-message:focus { border-color: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-git-commitrow { display: flex; gap: 6px; }
    #${PANEL_ID} .pa-git-generate, #${PANEL_ID} .pa-git-security { flex: none; height: 30px; padding: 0 10px; cursor: pointer; white-space: nowrap; background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-git-generate:hover:not(:disabled), #${PANEL_ID} .pa-git-security:hover:not(:disabled) { background: var(--color-panel-hover, #3a3a52); }
    #${PANEL_ID} .pa-git-generate:disabled, #${PANEL_ID} .pa-git-security:disabled { opacity: .45; cursor: default; }
    #${PANEL_ID} .pa-git-commit {
      flex: 1; height: 30px; cursor: pointer; border: 0; color: #fff; font-weight: 600;
      background: var(--color-accent, #5b4bd5);
    }
    #${PANEL_ID} .pa-git-commit:hover:not(:disabled) { filter: brightness(1.15); }
    #${PANEL_ID} .pa-git-commit:disabled { opacity: .45; cursor: default; }
    /* 合併、rebase…到一半：提交框上方的說明與「中止」 */
    #${PANEL_ID} .pa-git-operation { padding: 4px 8px; font-size: 13px; color: var(--pa-git-mod); border-left: 3px solid var(--pa-git-mod); background: color-mix(in srgb, var(--pa-git-mod) 12%, transparent); }
    #${PANEL_ID} .pa-git-abort { flex: none; height: 30px; padding: 0 10px; cursor: pointer; white-space: nowrap; color: var(--pa-git-del); background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-git-abort:hover:not(:disabled) { background: var(--color-panel-hover, #3a3a52); }
    #${PANEL_ID} .pa-git-abort:disabled { opacity: .45; cursor: default; }
    #${PANEL_ID} .pa-git-letter[data-letter="!"] { color: var(--pa-git-del); }
    /* 衝突檔的檢視：目前變更綠、來源變更藍紫（跟 VS Code 一樣的配法） */
    #${PANEL_ID} .pa-git-conflict pre { margin: 0; padding: 0 16px; white-space: pre; font-family: ${MONO_FONT}; }
    #${PANEL_ID} .pa-git-conflict-bar, #${PANEL_ID} .pa-git-conflict-bar *, #${PANEL_ID} .pa-git-conflict-actions, #${PANEL_ID} .pa-git-conflict-actions *, #${PANEL_ID} .pa-git-conflict-label { font-family: ${UI_FONT}; }
    #${PANEL_ID} .pa-git-conflict-bar { position: sticky; top: 0; left: 0; z-index: 1; display: flex; align-items: center; gap: 6px; padding: 6px 12px; font-size: 13px; background: var(--color-bg, #1e1e2e); border-bottom: 1px solid var(--pa-git-line); }
    #${PANEL_ID} .pa-git-conflict-bar .pa-git-btn { flex: none; height: 24px; padding: 0 8px; font-size: 13px; color: var(--color-text, #ffffffe6); }
    #${PANEL_ID} .pa-git-conflict-plain { color: var(--color-text-muted, #ffffffb0); }
    #${PANEL_ID} .pa-git-conflict-block { margin: 4px 0; border-top: 1px solid var(--pa-git-line); border-bottom: 1px solid var(--pa-git-line); }
    #${PANEL_ID} .pa-git-conflict-actions { display: flex; align-items: center; gap: 4px; padding: 2px 12px; font-size: 13px; }
    #${PANEL_ID} .pa-git-conflict-line { margin-left: auto; color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-git-conflict-label { padding: 1px 16px; font-size: 12px; font-weight: 600; }
    #${PANEL_ID} .pa-git-conflict-side[data-side="ours"] { background: color-mix(in srgb, var(--pa-git-add) 16%, transparent); }
    #${PANEL_ID} .pa-git-conflict-side[data-side="ours"] .pa-git-conflict-label { background: color-mix(in srgb, var(--pa-git-add) 34%, transparent); }
    #${PANEL_ID} .pa-git-conflict-side[data-side="theirs"] { background: color-mix(in srgb, var(--pa-git-info) 16%, transparent); }
    #${PANEL_ID} .pa-git-conflict-side[data-side="theirs"] .pa-git-conflict-label { background: color-mix(in srgb, var(--pa-git-info) 34%, transparent); }
    #${PANEL_ID} .pa-git-conflict-side[data-side="base"] { opacity: .7; }
    #${PANEL_ID} .pa-git-notice { font-size: 13px; color: var(--color-text-muted, #ffffff80); white-space: pre-wrap; overflow-wrap: anywhere; }
    #${PANEL_ID} .pa-git-notice[data-error="true"] { color: var(--color-status-error, #ff6b6b); }
    /* scroll-padding：用鍵盤選到的列不要被黏在上面的 repo 標題列蓋住 */
    #${PANEL_ID} .pa-git-list { flex: 1; min-height: 0; overflow: auto; scroll-padding-top: 34px; }
    #${PANEL_ID} .pa-git-group { display: flex; align-items: center; gap: 8px; padding: 6px 10px 3px 6px; font-size: 14px; font-weight: 600; cursor: pointer; user-select: none; }
    #${PANEL_ID} .pa-git-group:hover { background: var(--color-panel-hover, #ffffff14); }
    #${PANEL_ID} .pa-git-chevron { flex: none; width: 14px; text-align: center; font-size: 15px; line-height: 1; color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-git-count {
      min-width: 20px; padding: 0 6px; text-align: center; font-size: 12px; font-weight: 400; border-radius: 10px;
      background: var(--pa-git-pill);
    }
    #${PANEL_ID} .pa-git-spacer { flex: 1; }
    #${PANEL_ID} .pa-git-icon {
      width: 24px; height: 24px; padding: 0; cursor: pointer; font-size: 16px; line-height: 1; background: transparent; border: 0;
    }
    #${PANEL_ID} .pa-git-icon:hover { background: var(--pa-git-pill); }
    #${PANEL_ID} .pa-git-icon svg { display: block; margin: auto; }
    #${PANEL_ID} .pa-git-icon:disabled { opacity: .4; cursor: default; }
    #${PANEL_ID} .pa-git-file {
      display: flex; align-items: center; gap: 6px; padding: 0 6px 0 10px; cursor: pointer; box-sizing: border-box;
      /* 固定高度：滑過去才出現的按鈕、確認列的按鈕都比這矮，列不會被撐高而讓清單跳動 */
      height: 28px;
    }
    #${PANEL_ID} .pa-git-file .pa-git-icon { width: 22px; height: 22px; }
    #${PANEL_ID} .pa-git-file .pa-git-btn { height: 22px; padding: 0 8px; font-size: 13px; line-height: 18px; }
    #${PANEL_ID} .pa-git-file:hover { background: var(--color-panel-hover, #ffffff14); }
    #${PANEL_ID} .pa-git-file[aria-selected="true"] { background: var(--color-panel-hover, #ffffff24); }
    #${PANEL_ID} .pa-git-name { flex: none; max-width: 60%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${PANEL_ID} .pa-git-dir {
      flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 12px;
      color: var(--color-text-muted, #ffffff80);
    }
    #${PANEL_ID} .pa-git-actions { display: none; flex: none; }
    #${PANEL_ID} .pa-git-file:hover .pa-git-actions, #${PANEL_ID} .pa-git-file:focus-within .pa-git-actions { display: flex; }
    #${PANEL_ID} .pa-git-confirm { display: flex; align-items: center; gap: 6px; font-size: 13px; }
    #${PANEL_ID} .pa-git-letter { flex: none; width: 18px; text-align: center; font-weight: 700; }
    #${PANEL_ID} .pa-git-letter[data-letter="M"] { color: var(--pa-git-mod); }
    #${PANEL_ID} .pa-git-letter[data-letter="A"], #${PANEL_ID} .pa-git-letter[data-letter="U"] { color: var(--pa-git-add); }
    #${PANEL_ID} .pa-git-letter[data-letter="D"] { color: var(--pa-git-del); }
    #${PANEL_ID} .pa-git-letter[data-letter="R"], #${PANEL_ID} .pa-git-letter[data-letter="C"] { color: var(--pa-git-info); }
    #${PANEL_ID} .pa-git-diff { flex: 1; min-width: 0; min-height: 0; overflow: auto; font-size: 14px; line-height: 1.6; }
    /* 並排：兩欄等寬；列用 display: contents 讓左右兩格落在同一條格線上，長行折行時兩側高度自動對齊 */
    #${PANEL_ID} .pa-git-sbs { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); }
    #${PANEL_ID} .pa-git-row { display: contents; }
    #${PANEL_ID} .pa-git-cell { display: flex; gap: 8px; padding: 0 8px; min-width: 0; }
    #${PANEL_ID} .pa-git-cell:nth-child(2) { border-left: 2px solid var(--pa-git-line); }
    #${PANEL_ID} .pa-git-no { flex: none; width: 4ch; text-align: right; user-select: none; color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-git-code { flex: 1; min-width: 0; white-space: pre-wrap; overflow-wrap: anywhere; }
    #${PANEL_ID} .pa-git-cell[data-kind="add"] { background: var(--pa-git-add-bg); }
    #${PANEL_ID} .pa-git-cell[data-kind="del"] { background: var(--pa-git-del-bg); }
    /* 另一邊沒有對應行的地方畫斜線底紋（VS Code 的樣式） */
    #${PANEL_ID} .pa-git-cell[data-kind="empty"] { background: repeating-linear-gradient(-45deg, transparent 0 5px, color-mix(in srgb, var(--color-text, #ffffffe6) 14%, transparent) 5px 6px); }
    /* 行號後面標 +／−，色盲或底色看不清時也分得出 */
    #${PANEL_ID} .pa-git-cell[data-kind="add"] .pa-git-no::after { content: '+'; color: var(--pa-git-add); }
    #${PANEL_ID} .pa-git-cell[data-kind="del"] .pa-git-no::after { content: '−'; color: var(--pa-git-del); }
    #${PANEL_ID} .pa-git-cell[data-kind="context"] .pa-git-no::after { content: ' '; }
    #${PANEL_ID} .pa-git-no { width: 5ch; white-space: pre; }
    /* 逐行留言（diff-comments.js）：滑鼠移到行號，行號換成 💬 */
    #${PANEL_ID} .pa-git-cell[data-no] .pa-git-no { cursor: pointer; position: relative; }
    #${PANEL_ID} .pa-git-cell[data-no] .pa-git-no:hover { color: transparent; }
    #${PANEL_ID} .pa-git-cell[data-no] .pa-git-no:hover::before { content: '💬'; position: absolute; right: 0; color: var(--color-text, #ffffffe6); }
    #${PANEL_ID} .pa-git-cell[data-no] .pa-git-no:hover::after { color: transparent; }
    #${PANEL_ID} .pa-diff-comment {
      grid-column: 1 / -1; display: flex; flex-wrap: wrap; align-items: center; gap: 8px; padding: 6px 12px; user-select: none;
      border-left: 3px solid var(--color-accent, #8b7bff); background: color-mix(in srgb, var(--color-accent, #8b7bff) 14%, var(--color-bg-dark, #181828));
    }
    #${PANEL_ID} .pa-diff-comment-where, #${PANEL_ID} .pa-diff-comment-moved { flex: none; font-size: 12px; color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-diff-comment-moved { color: var(--pa-git-mod); }
    #${PANEL_ID} .pa-diff-comment-text { flex: 1; min-width: 0; white-space: pre-wrap; overflow-wrap: anywhere; }
    #${PANEL_ID} .pa-diff-comment-input {
      flex: 1 1 240px; min-width: 0; padding: 4px 8px; font: inherit; resize: vertical; user-select: text;
      color: var(--color-text, #ffffffe6); background: var(--color-bg-dark, #181828); border: 1px solid var(--color-border, #4a4a6a);
    }
    #${PANEL_ID} .pa-diff-comment-button { flex: none; padding: 2px 8px; font-size: 12px; cursor: pointer; color: inherit; background: transparent; border: 1px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-diff-comment-button:hover { background: #8b7bff2e; }
    #${PANEL_ID} .pa-diff-comment-send { width: auto; padding: 0 8px; white-space: nowrap; }
    /* 摺起來的未變更行：整條橫跨兩欄的暗色帶 */
    #${PANEL_ID} .pa-git-fold {
      grid-column: 1 / -1; padding: 3px 10px; cursor: pointer; text-align: left; border: 0;
      border-top: 1px solid var(--pa-git-line); border-bottom: 1px solid var(--pa-git-line);
      color: var(--color-text-muted, #ffffff80); background: color-mix(in srgb, var(--color-bg-dark, #000) 70%, transparent);
    }
    #${PANEL_ID} .pa-git-fold:hover { background: #8b7bff2e; color: var(--color-text, #ffffffe6); }
    #${PANEL_ID} .pa-git-raw { margin: 0; padding: 12px 16px; white-space: pre-wrap; }
    #${PANEL_ID} .pa-git-note { padding: 8px 16px; color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-git-empty { padding: 16px; color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-git-error { padding: 16px; color: var(--color-status-error, #ff6b6b); white-space: pre-wrap; }
    /* 圖譜 */
    /* 檢視區：上面一排分頁（像 VS Code 的編輯器分頁），下面是目前分頁的內容 */
    #${PANEL_ID} .pa-git-editor { flex: 1; min-width: 0; display: flex; flex-direction: column; }
    #${PANEL_ID} .pa-git-edtabs {
      flex: none; display: flex; height: 32px; overflow-x: auto; overflow-y: hidden; scrollbar-width: thin;
      border-bottom: 1px solid var(--pa-git-line); background: color-mix(in srgb, var(--color-bg-dark, #000) 35%, transparent);
    }
    #${PANEL_ID} .pa-git-edtab {
      flex: none; display: flex; align-items: center; gap: 6px; max-width: 240px; padding: 0 6px 0 12px; cursor: pointer; font-size: 13px;
      color: var(--color-text-muted, #ffffff99); border-right: 1px solid var(--pa-git-line); border-top: 2px solid transparent; user-select: none;
    }
    #${PANEL_ID} .pa-git-edtab:hover { background: var(--color-panel-hover, #ffffff14); }
    #${PANEL_ID} .pa-git-edtab[aria-selected="true"] { color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e); border-top-color: var(--color-accent-bright, #8b7bff); }
    /* 預覽分頁：斜體，下次點別的檔案會被取代；雙擊固定 */
    #${PANEL_ID} .pa-git-edtab[data-preview="true"] .pa-git-edtab-name { font-style: italic; }
    #${PANEL_ID} .pa-git-edtab-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #${PANEL_ID} .pa-git-edtab-icon { flex: none; color: var(--pa-git-info); }
    #${PANEL_ID} .pa-git-edtab-note { flex: none; font-size: 11px; color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-git-edtab-close { flex: none; width: 20px; height: 20px; padding: 0; border: 0; border-radius: 4px; background: none; color: inherit; cursor: pointer; visibility: hidden; }
    #${PANEL_ID} .pa-git-edtab:hover .pa-git-edtab-close, #${PANEL_ID} .pa-git-edtab[aria-selected="true"] .pa-git-edtab-close { visibility: visible; }
    #${PANEL_ID} .pa-git-edtab-close:hover { background: var(--color-panel-hover, #ffffff24); }
    #${PANEL_ID} .pa-git-edempty { flex: 1; display: flex; align-items: center; justify-content: center; }
    #${PANEL_ID} .pa-git-pageslot { flex: 1; min-height: 0; }
    #${PANEL_ID} .pa-git-commits-pane { flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; }
    /* 清單變窄時先把作者、時間欄收起來，把空間留給 commit 訊息 */
    #${PANEL_ID} .pa-git-commits-pane { container-type: inline-size; }
    /* 太窄時依序藏作者、時間（標題那格的 display 被拖曳線的樣式蓋過，要 !important 才會一起藏，不然標題在、內容不見） */
    @container (max-width: 560px) { #${PANEL_ID} .pa-git-author { display: none !important; } }
    @container (max-width: 460px) { #${PANEL_ID} .pa-git-time { display: none !important; } }
    /* 清單窄的時候，展開詳情改成上下疊：上面資訊、下面檔案樹 */
    @container (max-width: 760px) {
      #${PANEL_ID} .pa-git-cdetail { flex-direction: column; height: 440px; padding-left: 12px; }
      #${PANEL_ID} .pa-git-cdetail-info { flex: 1 1 0; min-height: 0; border-right: 0; border-bottom: 1px solid var(--pa-git-line); }
      #${PANEL_ID} .pa-git-cdetail-files { flex: 1 1 0; min-height: 0; }
    }
    #${PANEL_ID} .pa-git-commits { flex: 1; min-height: 0; overflow: auto; scrollbar-gutter: stable; }
    /* Graph 上方的工具列：Repo、分支篩選、顯示遠端分支、搜尋、Fetch、重新整理；太窄時換行 */
    #${PANEL_ID} .pa-git-graphbar {
      flex: none; display: flex; flex-wrap: wrap; align-items: center; gap: 6px 10px; padding: 5px 10px; font-size: 13px;
      border-bottom: 1px solid var(--pa-git-line);
    }
    #${PANEL_ID} .pa-git-graphbar-field { display: inline-flex; align-items: center; gap: 6px; min-width: 0; white-space: nowrap; color: var(--color-text-muted, #ffffff99); }
    #${PANEL_ID} .pa-git-graphbar-field[hidden] { display: none; }
    #${PANEL_ID} .pa-git-graphbar-check { cursor: pointer; user-select: none; }
    #${PANEL_ID} .pa-git-graphbar-check input { margin: 0; accent-color: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-git-graphbar-space { flex: 1 1 0; }
    #${PANEL_ID} .pa-git-graphbar .pa-git-btn { height: 24px; padding: 0 8px; font-size: 13px; color: var(--color-text, #ffffffe6); }
    #${PANEL_ID} .pa-git-graphbar .pa-git-btn:disabled { opacity: .5; cursor: default; }
    #${PANEL_ID} .pa-git-branch-button { max-width: 220px; overflow: hidden; text-overflow: ellipsis; }
    #${PANEL_ID} .pa-git-fetch { display: inline-flex; align-items: center; gap: 6px; }
    #${PANEL_ID} .pa-git-repo-select, #${PANEL_ID} .pa-git-search {
      height: 24px; box-sizing: border-box; padding: 0 6px; font: inherit; color: var(--color-text, #ffffffe6);
      background: var(--color-btn-bg, #2a2a3e); border: 1px solid var(--color-border, #4a4a6a);
    }
    #${PANEL_ID} .pa-git-repo-select { max-width: 200px; }
    #${PANEL_ID} .pa-git-search { flex: 0 1 200px; min-width: 90px; user-select: text; }
    #${PANEL_ID} .pa-git-search-count { min-width: 3em; font-size: 12px; white-space: nowrap; color: var(--color-text-muted, #ffffff99); }
    #${PANEL_ID} .pa-git-search-count:empty { display: none; }
    /* 符合搜尋的 commit：左邊一條色帶，目前那一筆再加底色 */
    #${PANEL_ID} .pa-git-commit-row[data-match] { box-shadow: inset 3px 0 0 var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-git-commit-row[data-match="current"] { background: color-mix(in srgb, var(--color-accent-bright, #8b7bff) 28%, transparent); }
    /* 欄位標題：跟每一列同樣的欄位寬度，圖譜欄右邊那條線可以左右拖曳 */
    #${PANEL_ID} .pa-git-commit-head {
      flex: none; display: flex; align-items: center; height: 26px; padding-right: 10px; overflow: hidden; scrollbar-gutter: stable;
      font-size: 12px; color: var(--color-text-muted, #ffffff80); border-bottom: 1px solid var(--pa-git-line);
    }
    #${PANEL_ID} .pa-git-head-graph { position: relative; flex: none; width: var(${GRAPH_WIDTH_VAR}); height: 100%; display: flex; align-items: center; padding-left: 8px; box-sizing: border-box; }
    /* 只有一兩條分支線時圖譜欄很窄，標題字放不下就截掉，不要蓋到「訊息」 */
    #${PANEL_ID} .pa-git-head-graph > span { min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
    #${PANEL_ID} .pa-git-splitter.pa-git-colhandle { position: absolute; right: -2px; top: 0; bottom: 0; z-index: 3; }
    #${PANEL_ID} .pa-git-commit-row { display: flex; align-items: center; height: ${ROW_HEIGHT}px; cursor: pointer; padding-right: 10px; }
    #${PANEL_ID} .pa-git-commit-row:hover { background: var(--color-panel-hover, #ffffff14); }
    #${PANEL_ID} .pa-git-commit-row[aria-selected="true"] { background: var(--color-panel-hover, #ffffff24); }
    #${PANEL_ID} .pa-git-graphcell { flex: none; display: block; width: var(${GRAPH_WIDTH_VAR}, 120px); }
    #${PANEL_ID} .pa-git-subject { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; display: flex; gap: 6px; align-items: center; }
    #${PANEL_ID} .pa-git-subject-text { overflow: hidden; text-overflow: ellipsis; }
    /* 分支／標籤：前面一格是線條的顏色＋圖示，後面是名稱，外框也用線條色（VS Code Git Graph） */
    #${PANEL_ID} .pa-git-badge {
      flex: none; display: inline-flex; align-items: stretch; max-width: 200px; overflow: hidden; font-size: 12px; line-height: 18px;
      border: 1px solid var(--pa-lane, var(--pa-git-line)); border-radius: 3px; color: var(--color-text, #ffffffe6);
    }
    #${PANEL_ID} .pa-git-badge-icon { flex: none; padding: 0 4px; color: #fff; background: var(--pa-lane, var(--pa-git-line)); font-size: 11px; }
    #${PANEL_ID} .pa-git-badge-name { min-width: 0; padding: 0 6px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    /* 目前所在的分支：名稱加粗；遠端分支外框虛線；標籤用警示色 */
    #${PANEL_ID} .pa-git-badge[data-kind="head"] .pa-git-badge-name { font-weight: 700; }
    #${PANEL_ID} .pa-git-badge[data-kind="remote"] { border-style: dashed; }
    #${PANEL_ID} .pa-git-badge[data-kind="remote"] .pa-git-badge-name { color: var(--color-text-muted, #ffffff99); }
    #${PANEL_ID} .pa-git-badge[data-kind="tag"] { --pa-lane: var(--pa-git-warn); }
    #${PANEL_ID} .pa-git-meta { flex: none; font-size: 12px; color: var(--color-text-muted, #ffffff80); white-space: nowrap; margin-left: 8px; }
    #${PANEL_ID} .pa-git-author { width: var(${AUTHOR_WIDTH_VAR}, 90px); overflow: hidden; text-overflow: ellipsis; }
    /* 標題的作者欄要讓左邊那條拖曳線露出來（overflow 不能截），線放在跟訊息欄之間的空隙 */
    #${PANEL_ID} .pa-git-head-author { position: relative; overflow: visible; align-self: stretch; display: flex; align-items: center; }
    #${PANEL_ID} .pa-git-splitter.pa-git-colhandle-left { right: auto; left: -6px; }
    #${PANEL_ID} .pa-git-time { width: 112px; }
    #${PANEL_ID} .pa-git-hashcol { width: 64px; }
    #${PANEL_ID} .pa-git-more { width: 100%; height: 32px; cursor: pointer; background: transparent; border: 0; color: var(--color-text-muted, #ffffff80); }
    /* 點開的 commit：那一列下面展開，左邊資訊、右邊檔案樹，各自捲動 */
    #${PANEL_ID} .pa-git-cdetail {
      position: relative; display: flex; height: 260px; cursor: default;
      background: color-mix(in srgb, var(--color-bg-dark, #000) 55%, transparent);
      border-top: 1px solid var(--pa-git-line); border-bottom: 1px solid var(--pa-git-line);
      padding-left: var(${GRAPH_WIDTH_VAR}, 120px); box-sizing: border-box;
    }
    #${PANEL_ID} .pa-git-cdetail-info { flex: 1; min-width: 0; overflow: auto; padding: 10px 12px; font-size: 13px; line-height: 1.6; border-right: 1px solid var(--pa-git-line); }
    #${PANEL_ID} .pa-git-cdetail-line { overflow-wrap: anywhere; }
    #${PANEL_ID} .pa-git-cdetail-line .pa-git-icon { margin-left: 4px; }
    #${PANEL_ID} .pa-git-cdetail-email { color: var(--pa-git-info); }
    #${PANEL_ID} .pa-git-cdetail-link { padding: 0; border: 0; background: none; cursor: pointer; font: inherit; color: var(--pa-git-info); text-decoration: underline; }
    #${PANEL_ID} .pa-git-cdetail-message { margin: 12px 0 0; white-space: pre-wrap; overflow-wrap: anywhere; font: inherit; }
    #${PANEL_ID} .pa-git-cdetail-files { flex: 1; min-width: 0; overflow: auto; padding: 6px 28px 6px 0; font-size: 13px; }
    #${PANEL_ID} .pa-git-cdetail-close { position: absolute; top: 4px; right: 6px; }
    /* 詳情下緣：可以上下拖的線，平常跟邊框同色，滑過才變亮 */
    #${PANEL_ID} .pa-git-splitter.pa-git-cdetail-resize { position: absolute; left: 0; right: 0; bottom: -3px; height: 6px; z-index: 2; background: transparent; }
    #${PANEL_ID} .pa-git-splitter.pa-git-cdetail-resize:hover, #${PANEL_ID} .pa-git-splitter.pa-git-cdetail-resize[data-dragging="true"] { background: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-git-tree-dir, #${PANEL_ID} .pa-git-tree-file { display: flex; align-items: center; gap: 6px; min-height: 22px; cursor: pointer; white-space: nowrap; }
    #${PANEL_ID} .pa-git-tree-dir:hover, #${PANEL_ID} .pa-git-tree-file:hover { background: var(--color-panel-hover, #ffffff14); }
    #${PANEL_ID} .pa-git-tree-file[aria-selected="true"] { background: var(--color-panel-hover, #ffffff24); }
    #${PANEL_ID} .pa-git-tree-chevron { width: 1em; color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-git-tree-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
    #${PANEL_ID} .pa-git-tree-file .pa-git-tree-name { margin-left: calc(1em + 6px); color: var(--pa-git-info); }
    #${PANEL_ID} .pa-git-tree-file[data-letter="A"] .pa-git-tree-name, #${PANEL_ID} .pa-git-tree-file[data-letter="U"] .pa-git-tree-name { color: var(--pa-git-add); }
    #${PANEL_ID} .pa-git-tree-file[data-letter="D"] .pa-git-tree-name { color: var(--pa-git-del); text-decoration: line-through; }
    #${PANEL_ID} .pa-git-tree-counts { flex: none; color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-git-tree-counts .pa-git-stat-del { margin-left: 0; }
    #${PANEL_ID} .pa-git-tree-file .pa-git-letter { margin-left: auto; }
    /* 可拖曳的分隔線：看得到的是 4px，::before 把可以抓的範圍往兩邊多放寬一點 */
    #${PANEL_ID} .pa-git-splitter { flex: none; position: relative; z-index: 1; background: color-mix(in srgb, var(--color-text, #e0e0f0) 30%, transparent); touch-action: none; }
    #${PANEL_ID} .pa-git-splitter::before { content: ''; position: absolute; }
    #${PANEL_ID} .pa-git-splitter[data-axis="x"] { width: 4px; cursor: col-resize; }
    #${PANEL_ID} .pa-git-splitter[data-axis="x"]::before { inset: 0 -3px; }
    #${PANEL_ID} .pa-git-splitter[data-axis="y"] { height: 4px; cursor: row-resize; }
    #${PANEL_ID} .pa-git-splitter[data-axis="y"]::before { inset: -3px 0; }
    #${PANEL_ID} .pa-git-splitter:hover, #${PANEL_ID} .pa-git-splitter[data-dragging="true"] { background: var(--color-accent-bright, #8b7bff); box-shadow: 0 0 0 1px var(--color-accent-bright, #8b7bff); }

    /* 載入中的小轉圈、通知（成功／一般／錯誤，可帶「復原」「重試」按鈕） */
    @keyframes pa-git-spin { to { transform: rotate(360deg); } }
    #${PANEL_ID} .pa-git-spinner {
      display: inline-block; width: 11px; height: 11px; margin-right: 6px; vertical-align: -2px; box-sizing: border-box;
      border: 2px solid currentColor; border-right-color: transparent; border-radius: 50%; animation: pa-git-spin .8s linear infinite;
    }
    #${PANEL_ID} .pa-git-notice { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; }
    #${PANEL_ID} .pa-git-notice[data-kind="success"] { color: var(--pa-git-add); }
    #${PANEL_ID} .pa-git-link {
      padding: 0 6px; cursor: pointer; background: transparent; border: 1px solid currentColor; font-size: 12px; line-height: 20px;
      color: var(--color-accent-bright, #8b7bff);
    }
    #${PANEL_ID} .pa-git-link:hover { background: var(--pa-git-pill); }
    #${PANEL_ID} .pa-git-retry { margin-top: 8px; display: block; }
    /* 變更分頁右側與圖譜詳細資料的 diff：上方一條標題列（檔名、+N −M、上一處／下一處） */
    #${PANEL_ID} .pa-git-pane { flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; }
    #${PANEL_ID} .pa-git-diffhead {
      flex: none; display: flex; align-items: center; gap: 10px; min-height: 32px; padding: 2px 10px; box-sizing: border-box;
      border-bottom: 1px solid var(--pa-git-line);
    }
    #${PANEL_ID} .pa-git-diffhead[hidden] { display: none; }
    #${PANEL_ID} .pa-git-diffhead .pa-git-name { max-width: 50%; font-weight: 600; }
    #${PANEL_ID} .pa-git-stat { flex: none; font-size: 13px; font-weight: 600; white-space: nowrap; }
    #${PANEL_ID} .pa-git-stat-add { color: var(--pa-git-add); }
    #${PANEL_ID} .pa-git-stat-del { color: var(--pa-git-del); margin-left: 6px; }
    #${PANEL_ID} .pa-git-diffnav { flex: none; display: flex; gap: 2px; }
    /* 鍵盤操作：清單可以聚焦，聚焦時畫一圈外框 */
    #${PANEL_ID} .pa-git-list:focus-visible, #${PANEL_ID} .pa-git-section-list:focus-visible, #${PANEL_ID} .pa-git-commits:focus-visible, #${PANEL_ID} .pa-git-detail-files:focus-visible, #${PANEL_ID} .pa-git-diff:focus-visible {
      outline: 1px solid var(--color-accent-bright, #8b7bff); outline-offset: -1px;
    }
    /* 提示：複製成功、已復原…，面板底部中間短暫出現 */
    #${PANEL_ID} .pa-git-toast {
      position: absolute; left: 50%; bottom: 16px; transform: translateX(-50%); z-index: 5; max-width: 80%; padding: 6px 14px;
      font-size: 13px; pointer-events: none; color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e);
      border: 1px solid var(--pa-git-line); box-shadow: 0 2px 8px #0006;
    }
    #${PANEL_ID} .pa-git-toast[hidden] { display: none; }
    /* 右鍵選單 */
    .${MENU_CLASS} {
      position: fixed; z-index: 1000; min-width: 200px; padding: 4px 0; font-size: 14px; user-select: none;
      /* 分支很多的 repo：選單比視窗高就自己捲 */
      max-height: calc(100vh - 16px); box-sizing: border-box; overflow-y: auto;
      color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e);
      border: 1px solid var(--pa-git-line); box-shadow: 0 4px 14px #0007;
    }
    .${MENU_CLASS}, .${MENU_CLASS} * { font-family: ${UI_FONT}; }
    .${MENU_CLASS} button {
      display: block; width: 100%; padding: 5px 16px; cursor: pointer; text-align: left; font: inherit; color: inherit;
      background: transparent; border: 0; white-space: nowrap;
    }
    .${MENU_CLASS} button:hover:not(:disabled), .${MENU_CLASS} button:focus-visible { background: var(--color-panel-hover, #3a3a52); outline: none; }
    .${MENU_CLASS} button:disabled { opacity: .4; cursor: default; }
    .${MENU_CLASS} button small { display: block; font-size: 12px; color: var(--color-text-muted, #ffffff80); }
    .${MENU_CLASS} hr { margin: 4px 0; border: 0; border-top: 1px solid var(--pa-git-line); }

    /* ---- 檔案分頁（git-files.js）：檔案樹＋唯讀檢視 ---- */
    #${PANEL_ID} .pa-files-searchbox { flex: none; padding: 8px; }
    #${PANEL_ID} .pa-files-search {
      width: 100%; box-sizing: border-box; height: 28px; padding: 0 8px; font: inherit; font-size: 14px; outline: none;
      background: var(--color-bg-dark, #181828); color: var(--color-text, #ffffffe6); border: 1px solid var(--color-border, #4a4a6a);
    }
    #${PANEL_ID} .pa-files-search:focus { border-color: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-files-tree { flex: 1; min-height: 0; overflow: auto; padding-bottom: 8px; }
    #${PANEL_ID} .pa-files-tree:focus-visible, #${PANEL_ID} .pa-files-body:focus-visible { outline: 1px solid var(--color-accent-bright, #8b7bff); outline-offset: -1px; }
    #${PANEL_ID} .pa-files-row {
      display: flex; align-items: center; gap: 4px; height: 26px; padding-right: 8px; box-sizing: border-box; cursor: pointer; white-space: nowrap;
    }
    #${PANEL_ID} .pa-files-row:hover { background: var(--color-panel-hover, #ffffff14); }
    #${PANEL_ID} .pa-files-row[aria-selected="true"] { background: var(--color-panel-hover, #ffffff24); }
    #${PANEL_ID} .pa-files-loading { color: var(--color-text-muted, #ffffff80); font-size: 13px; cursor: default; }
    #${PANEL_ID} .pa-files-chevron { flex: none; width: 14px; text-align: center; font-size: 13px; color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-files-icon {
      flex: none; width: 18px; height: 16px; display: inline-flex; align-items: center; justify-content: center; box-sizing: border-box;
      border-radius: 3px; font-size: 9px; font-weight: 700; line-height: 1; letter-spacing: -0.3px;
    }
    /* 資料夾圖示：一個有分頁耳朵的小資料夾，顏色依資料夾名字 */
    #${PANEL_ID} .pa-files-folder { position: relative; background: none; }
    #${PANEL_ID} .pa-files-folder::before {
      content: ''; position: absolute; left: 1px; right: 1px; top: 3px; bottom: 1px; border-radius: 2px; background: var(--pa-icon-color, #7f9bb5);
    }
    #${PANEL_ID} .pa-files-folder::after {
      content: ''; position: absolute; left: 1px; top: 1px; width: 7px; height: 3px; border-radius: 2px 2px 0 0; background: var(--pa-icon-color, #7f9bb5);
    }
    #${PANEL_ID} .pa-files-folder[data-open="true"]::before { filter: brightness(1.25); }
    #${PANEL_ID} .pa-files-name { overflow: hidden; text-overflow: ellipsis; }
    #${PANEL_ID} .pa-files-dir { overflow: hidden; text-overflow: ellipsis; margin-left: 6px; font-size: 12px; color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-files-spacer { flex: 1; }
    #${PANEL_ID} .pa-files-letter { flex: none; width: 16px; text-align: center; font-weight: 700; font-size: 13px; }
    #${PANEL_ID} .pa-files-dot { flex: none; width: 8px; height: 8px; margin-right: 4px; border-radius: 50%; background: currentColor; }
    /* Git 狀態：檔名跟著上色；被 .gitignore 忽略的整列變淡（灰色） */
    #${PANEL_ID} .pa-files-row[data-status="modified"] { color: var(--pa-git-mod); }
    #${PANEL_ID} .pa-files-row[data-status="added"] { color: var(--pa-git-add); }
    #${PANEL_ID} .pa-files-row[data-status="deleted"], #${PANEL_ID} .pa-files-row[data-status="conflict"] { color: var(--pa-git-del); }
    #${PANEL_ID} .pa-files-row[data-status="deleted"] .pa-files-name { text-decoration: line-through; }
    #${PANEL_ID} .pa-files-row[data-ignored="true"] { opacity: 0.5; }
    #${PANEL_ID} .pa-files-viewer { flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; }
    #${PANEL_ID} .pa-files-head .pa-git-link[aria-pressed="true"] { background: var(--pa-git-pill); }
    #${PANEL_ID} .pa-files-toggle { margin-left: auto; display: flex; gap: 4px; }
    #${PANEL_ID} .pa-files-head > .pa-git-link:last-child { margin-left: 8px; }
    #${PANEL_ID} .pa-files-body { flex: 1; min-height: 0; overflow: auto; }
    #${PANEL_ID} .pa-files-ide-hint { display: flex; align-items: flex-start; gap: 8px; padding: 4px 10px; font-size: 12px; line-height: 1.5; color: var(--color-text, #fff); background: var(--color-panel, #2d2f3d); border-bottom: 1px solid var(--color-border, #4a4a6a); }
    #${PANEL_ID} .pa-files-ide-hint[hidden] { display: none; }
    #${PANEL_ID} .pa-files-ide-hint > span { flex: 1; min-width: 0; }
    /* HTML 預覽：iframe 填滿檢視區（網頁自己捲動），底色用白色，免得深色主題下透明的網頁看不清 */
    #${PANEL_ID} .pa-files-body:has(> .pa-files-htmlframe) { overflow: hidden; }
    #${PANEL_ID} .pa-files-htmlframe { display: block; width: 100%; height: 100%; border: 0; background: #fff; }
    #${PANEL_ID} .pa-files-code { min-width: max-content; padding: 6px 0; }
    #${PANEL_ID} .pa-files-line { display: flex; }
    /* 點過的那一行（像 VS Code 的目前行）：細框，不蓋掉 diff 的紅綠底色 */
    #${PANEL_ID} .pa-files-line.is-current, #${PANEL_ID} .pa-git-cell.is-current { outline: 1px solid color-mix(in srgb, var(--color-text, #ffffffe6) 35%, transparent); outline-offset: -1px; }
    #${PANEL_ID} .pa-files-no {
      flex: none; width: 5ch; padding: 0 12px; text-align: right; user-select: none; position: sticky; left: 0;
      color: var(--color-text-muted, #ffffff80); background: var(--color-bg, #1e1e2e);
    }
    #${PANEL_ID} .pa-files-text { white-space: pre; padding-right: 24px; }
    /* 游標所在那行最後的 blame：淡色斜體，選取文字時不會選到它 */
    #${PANEL_ID} .pa-git-blame { padding-left: 32px; font-style: italic; color: var(--color-text-muted, #ffffff66); opacity: 0.75; user-select: none; }
    #${PANEL_ID} .pa-files-blame { flex: none; padding-left: 32px; white-space: pre; font-style: italic; color: var(--color-text-muted, #ffffff66); opacity: 0.75; user-select: none; }
    #${PANEL_ID} .pa-files-notice { padding: 10px 16px; font-size: 13px; color: var(--color-text-muted, #ffffff80); background: var(--pa-git-pill); }
    #${PANEL_ID} .pa-files-imagebox {
      padding: 16px; display: flex; justify-content: center; min-height: 100%; box-sizing: border-box;
      background: repeating-conic-gradient(var(--pa-git-pill) 0% 25%, transparent 0% 50%) 50% / 20px 20px;
    }
    #${PANEL_ID} .pa-files-image { max-width: 100%; height: auto; align-self: flex-start; }
    /* PDF：WebView2 內建檢視器，自己有捲動與工具列，鋪滿右邊檢視 */
    #${PANEL_ID} .pa-files-pdf { display: block; width: 100%; height: 100%; min-height: 420px; border: 0; background: #fff; }
    /* Markdown 預覽（參考 HackMD）：置中的舒適欄寬與行距、標題底線、行內程式碼用紅色系、程式碼區塊有框、
       引用區塊彩色左邊條、表格表頭底色＋斑馬紋、任務清單勾選框。顏色全走主題變數，深色／淺色／自訂主題都跟著變 */
    #${PANEL_ID} .pa-files-markdown {
      --pa-md-line: color-mix(in srgb, var(--color-text, #ffffffe6) 22%, transparent);
      --pa-md-tint: color-mix(in srgb, var(--color-text, #ffffffe6) 6%, transparent);
      margin: 0 auto; padding: 28px 32px 72px; max-width: 820px; box-sizing: border-box;
      font-size: 16px; line-height: 1.8; overflow-wrap: anywhere;
    }
    #${PANEL_ID} .pa-files-markdown, #${PANEL_ID} .pa-files-markdown * { font-family: ${UI_FONT}; }
    #${PANEL_ID} .pa-files-markdown > :first-child { margin-top: 0; }
    #${PANEL_ID} .pa-files-markdown p, #${PANEL_ID} .pa-files-markdown ul, #${PANEL_ID} .pa-files-markdown ol,
    #${PANEL_ID} .pa-files-markdown pre, #${PANEL_ID} .pa-files-markdown blockquote, #${PANEL_ID} .pa-files-markdown table { margin: 0 0 1.1em; }
    #${PANEL_ID} .pa-files-markdown h1, #${PANEL_ID} .pa-files-markdown h2, #${PANEL_ID} .pa-files-markdown h3,
    #${PANEL_ID} .pa-files-markdown h4, #${PANEL_ID} .pa-files-markdown h5, #${PANEL_ID} .pa-files-markdown h6 { margin: 1.6em 0 0.7em; font-weight: 700; line-height: 1.35; scroll-margin-top: 12px; }
    #${PANEL_ID} .pa-files-markdown h1, #${PANEL_ID} .pa-files-markdown h2 { padding-bottom: 0.3em; border-bottom: 1px solid var(--pa-md-line); }
    #${PANEL_ID} .pa-files-markdown h1 { font-size: 2em; }
    #${PANEL_ID} .pa-files-markdown h2 { font-size: 1.6em; }
    #${PANEL_ID} .pa-files-markdown h3 { font-size: 1.3em; }
    #${PANEL_ID} .pa-files-markdown h4 { font-size: 1.1em; }
    #${PANEL_ID} .pa-files-markdown h5, #${PANEL_ID} .pa-files-markdown h6 { font-size: 1em; color: var(--color-text-muted, #ffffff99); }
    #${PANEL_ID} .pa-files-markdown ul, #${PANEL_ID} .pa-files-markdown ol { padding-left: 1.7em; }
    #${PANEL_ID} .pa-files-markdown li { margin: 0.25em 0; }
    #${PANEL_ID} .pa-files-markdown li > ul, #${PANEL_ID} .pa-files-markdown li > ol { margin: 0.25em 0; }
    /* 任務清單：pulldown-cmark 輸出 <li><input type=checkbox disabled>；拿掉項目符號，勾選框縮進到符號的位置 */
    #${PANEL_ID} .pa-files-markdown li:has(> input[type="checkbox"]) { list-style: none; margin-left: -1.4em; }
    #${PANEL_ID} .pa-files-markdown input[type="checkbox"] { margin: 0 0.55em 0 0; vertical-align: middle; accent-color: var(--color-accent-bright, #8b7bff); }
    #${PANEL_ID} .pa-files-markdown code, #${PANEL_ID} .pa-files-markdown pre, #${PANEL_ID} .pa-files-markdown kbd { font-family: ${MONO_FONT}; font-size: 0.88em; }
    #${PANEL_ID} .pa-files-markdown code { padding: 0.15em 0.45em; color: var(--pa-git-del); background: var(--pa-git-pill); border-radius: 4px; }
    #${PANEL_ID} .pa-files-markdown pre { padding: 14px 16px; overflow: auto; line-height: 1.55; background: var(--pa-md-tint); border: 1px solid var(--pa-md-line); border-radius: 6px; }
    #${PANEL_ID} .pa-files-markdown pre code { padding: 0; color: inherit; background: none; border-radius: 0; font-size: 1em; }
    #${PANEL_ID} .pa-files-markdown kbd { padding: 0.1em 0.45em; border: 1px solid var(--pa-md-line); border-bottom-width: 2px; border-radius: 4px; background: var(--pa-md-tint); }
    #${PANEL_ID} .pa-files-markdown blockquote { padding: 0.5em 1.1em; color: var(--color-text-muted, #ffffffb3); background: color-mix(in srgb, var(--pa-git-info) 9%, transparent); border-left: 4px solid var(--pa-git-info); border-radius: 0 6px 6px 0; }
    #${PANEL_ID} .pa-files-markdown blockquote > :last-child { margin-bottom: 0; }
    /* 表格：寬的時候自己橫向捲動，不撐破欄寬 */
    #${PANEL_ID} .pa-files-markdown table { display: block; width: max-content; max-width: 100%; overflow-x: auto; border-collapse: collapse; }
    #${PANEL_ID} .pa-files-markdown th, #${PANEL_ID} .pa-files-markdown td { padding: 7px 14px; border: 1px solid var(--pa-md-line); }
    #${PANEL_ID} .pa-files-markdown th { font-weight: 700; text-align: left; background: var(--pa-git-pill); }
    #${PANEL_ID} .pa-files-markdown tbody tr:nth-child(even) { background: var(--pa-md-tint); }
    #${PANEL_ID} .pa-files-markdown a { color: var(--color-accent-bright, #8b7bff); text-decoration: none; }
    #${PANEL_ID} .pa-files-markdown a:hover { text-decoration: underline; }
    #${PANEL_ID} .pa-files-markdown img { max-width: 100%; height: auto; border-radius: 4px; }
    #${PANEL_ID} .pa-files-markdown hr { height: 0; margin: 1.8em 0; border: 0; border-top: 2px solid var(--pa-md-line); }
    /* 程式碼區塊：外框放語言標籤（從 data-lang 畫）與複製鈕，滑鼠移上去時複製鈕取代標籤 */
    #${PANEL_ID} .pa-md-code { position: relative; margin: 0 0 1.1em; }
    #${PANEL_ID} .pa-files-markdown .pa-md-code pre { margin: 0; }
    #${PANEL_ID} .pa-md-code[data-lang]::before {
      content: attr(data-lang); position: absolute; top: 6px; right: 10px; padding: 0 6px; pointer-events: none;
      font: 600 11px/18px ${UI_FONT}; letter-spacing: 0.04em; text-transform: uppercase; border-radius: 3px;
      color: var(--color-text-muted, #ffffff99); background: var(--color-bg, #1e1e2e);
    }
    #${PANEL_ID} .pa-md-copy {
      position: absolute; top: 5px; right: 8px; z-index: 1; padding: 1px 8px; opacity: 0; cursor: pointer;
      font: 12px/18px ${UI_FONT}; color: var(--color-text, #ffffffe6); background: var(--color-bg, #1e1e2e);
      border: 1px solid var(--pa-md-line); border-radius: 4px;
    }
    #${PANEL_ID} .pa-md-code:hover .pa-md-copy, #${PANEL_ID} .pa-md-copy:focus-visible { opacity: 1; }
    #${PANEL_ID} .pa-md-code:hover::before { opacity: 0; }
    /* mermaid 圖：畫好後取代原始文字（原始文字只是藏起來，複製鈕仍複製原始碼） */
    #${PANEL_ID} .pa-md-code.pa-has-diagram::before, #${PANEL_ID} .pa-md-code.pa-has-diagram > .pa-md-copy { display: none; }
    #${PANEL_ID} .pa-md-mermaid { position: relative; padding: 14px 16px; overflow: auto; text-align: center; background: var(--pa-md-tint); border: 1px solid var(--pa-md-line); border-radius: 6px; }
    #${PANEL_ID} .pa-md-mermaid-tools { position: absolute; top: 5px; right: 8px; z-index: 1; display: flex; gap: 6px; }
    #${PANEL_ID} .pa-md-mermaid-tools .pa-md-copy { position: static; opacity: 0.75; }
    #${PANEL_ID} .pa-md-mermaid:hover .pa-md-copy, #${PANEL_ID} .pa-md-mermaid-tools .pa-md-copy:focus-visible { opacity: 1; }
    #${PANEL_ID} .pa-md-mermaid svg { max-width: 100%; height: auto; }
    #${PANEL_ID} .pa-md-mermaid-error { margin-top: 6px; font: 12px/1.5 ${UI_FONT}; color: #e5534b; white-space: pre-wrap; }
    /* 內文置中，右側欄放目錄；容器夠寬（內文＋兩側各 TOC 寬）才顯示，不夠就藏起來、內文維持置中 */
    #${PANEL_ID} .pa-md-layout { container-type: inline-size; display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 820px) minmax(0, 1fr); align-items: start; }
    #${PANEL_ID} .pa-md-layout > .pa-files-markdown { grid-column: 2; grid-row: 1; width: 100%; margin: 0; }
    #${PANEL_ID} .pa-md-toc {
      grid-column: 3; grid-row: 1; position: sticky; top: 24px; align-self: start; justify-self: start; box-sizing: border-box;
      width: min(260px, 100%); max-height: 75vh; margin-top: 28px; padding: 0 12px; overflow: auto;
      font: 13px/1.5 ${UI_FONT}; border-left: 2px solid var(--pa-git-line);
    }
    #${PANEL_ID} .pa-md-toc-title { margin-bottom: 6px; font-weight: 700; color: var(--color-text-muted, #ffffff99); }
    #${PANEL_ID} .pa-md-toc-item {
      display: block; width: 100%; padding: 2px 0 2px calc((var(--level, 1) - 1) * 12px); overflow: hidden; text-align: left;
      font: inherit; white-space: nowrap; text-overflow: ellipsis; color: var(--color-text-muted, #ffffffb3); background: none; border: 0; cursor: pointer;
    }
    #${PANEL_ID} .pa-md-toc-item:hover { color: var(--color-accent-bright, #8b7bff); }
    @container (max-width: 1279px) { #${PANEL_ID} .pa-md-toc { display: none; } }
    #${PANEL_ID} .pa-files-docx { max-width: none; }
    #${PANEL_ID} .pa-files-docx img { max-width: 100%; height: auto; }
    #${PANEL_ID} .pa-files-docx p, #${PANEL_ID} .pa-files-docx li, #${PANEL_ID} .pa-files-docx td, #${PANEL_ID} .pa-files-docx th { white-space: pre-wrap; }
    #${PANEL_ID} .pa-files-docx p { margin: 0 0 0.6em; }
    #${PANEL_ID} .pa-files-docx td, #${PANEL_ID} .pa-files-docx th { vertical-align: top; }
    #${PANEL_ID} .pa-files-docx .pa-docx-missing { color: var(--color-text-muted, #ffffff80); }
    #${PANEL_ID} .pa-files-sheets { display: flex; flex-wrap: wrap; gap: 4px; padding: 6px 12px; border-bottom: 1px solid var(--pa-git-line); }
    #${PANEL_ID} .pa-files-sheet { overflow: auto; padding: 0 0 24px; font-family: ${UI_FONT}; font-size: 13px; }
    #${PANEL_ID} .pa-files-sheet table { border-collapse: collapse; }
    #${PANEL_ID} .pa-files-sheet td, #${PANEL_ID} .pa-files-sheet th { padding: 2px 8px; border: 1px solid var(--pa-git-line); white-space: pre; vertical-align: top; }
    #${PANEL_ID} .pa-files-sheet th { position: sticky; top: 0; font-weight: 600; color: var(--color-text-muted, #ffffff99); background: var(--pa-git-pill); }
    #${PANEL_ID} .pa-files-sheet tbody th { position: static; text-align: right; }
    #${PANEL_ID} .pa-files-sheet td.pa-num { text-align: right; }

    /* ---- 停靠區：終端機上方的面板（git-dock.js）---- */
    #${PANEL_ID} { border-bottom: 0; }
    /* 49：在跳出視窗的遮罩（z-index 50）底下，設定等視窗打開時這條線不會壓在上面 */
    #pa-dock-splitter { position: fixed; z-index: 49; background: color-mix(in srgb, var(--color-text, #e0e0f0) 30%, transparent); cursor: row-resize; touch-action: none; }
    #pa-dock-splitter::before { content: ''; position: absolute; inset: -3px 0; }
    #pa-dock-splitter:hover, #pa-dock-splitter[data-dragging="true"] { background: var(--color-accent-bright, #8b7bff); box-shadow: 0 0 0 1px var(--color-accent-bright, #8b7bff); }
  `;

  window.__paGitStyle = { build };
})();
