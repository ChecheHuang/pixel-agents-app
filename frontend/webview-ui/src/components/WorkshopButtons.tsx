// Buttons the workshop adds to this UI. Drawn here so they are simply part of the page (the
// workshop used to watch the DOM and re-insert them after every re-render); what a press does
// still lives in the workshop's shell-terminal.js, which listens for clicks on these ids and
// styles them. Keep the ids: command-palette.js and chat-tools.js look them up too.

/** After the launch "+" in the bottom toolbar: new chat, earlier chats, plain terminal. */
export function WorkshopToolbarButtons() {
  return (
    <>
      <button
        id="pa-chat-button"
        type="button"
        title={
          '新對話：不用選資料夾，直接跟 Claude 聊（每段對話有自己的空資料夾）\n以前的對話：按右邊的 ▲ 或對這顆按右鍵'
        }
        aria-label="新對話"
      >
        💬
      </button>
      <button
        id="pa-chat-history"
        type="button"
        title="以前的對話：點一下接著聊、搬到專案"
        aria-label="以前的對話"
      >
        ▲
      </button>
      <button
        id="pa-shell-button"
        type="button"
        title="開終端機（不跑 Claude）"
        aria-label="開終端機"
        aria-haspopup="menu"
        aria-expanded="false"
      >
        {'>_'}
      </button>
    </>
  );
}

/** Under the last agent card: another agent (folder menu), and a new chat in one press. */
export function WorkshopCardBarButtons() {
  return (
    <>
      <button
        id="pa-avatar-add"
        type="button"
        title="再開一個 agent：選資料夾（跟左下的「+」一樣；要多開幾個就多按幾次）"
        aria-label="開新的 agent"
        aria-haspopup="menu"
        aria-expanded="false"
      >
        +
      </button>
      <button
        id="pa-avatar-chat"
        type="button"
        title="新對話：不用選資料夾，直接跟 Claude 聊（每段對話有自己的空資料夾）"
        aria-label="新對話"
      >
        💬
      </button>
    </>
  );
}
