// Buttons the workshop adds to this UI. Drawn here so they are simply part of the page (the
// workshop used to watch the DOM and re-insert them after every re-render); what a press does
// still lives in the workshop's shell-terminal.js, which listens for clicks on these ids and
// styles them. Keep the ids: command-palette.js and chat-tools.js look them up too.
// These are the only launch buttons in the workshop: the bottom toolbar's own are not drawn there.

/** Under the last agent card: another agent (folder menu), and a new chat in one press. */
export function WorkshopCardBarButtons() {
  return (
    <>
      <button
        id="pa-avatar-add"
        type="button"
        title="開 agent：選資料夾（要多開幾個就多按幾次）；終端機、以前的對話也在這裡"
        aria-label="開新的 agent"
        aria-haspopup="menu"
        aria-expanded="false"
      >
        <span aria-hidden="true">+</span>
        <small>開 agent</small>
      </button>
      <button
        id="pa-avatar-chat"
        type="button"
        title={
          '新對話：不用選資料夾，直接跟 Claude 聊（每段對話有自己的空資料夾）\n按右鍵：以前的對話'
        }
        aria-label="新對話"
      >
        <span aria-hidden="true">💬</span>
        <small>新對話</small>
      </button>
    </>
  );
}
