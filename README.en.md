# 工坊 (Workshop)

**English** | [繁體中文](README.md)

A desktop app (Tauri 2 + Rust) that turns your Claude Code agents into characters in a pixel-art office.
Click a character to jump into its terminal. Around that it adds Git and file viewers, a built-in browser agents can drive through MCP, plain terminals, themes, and more.

![Four agents at work: one asks a question, you click it, answer, and it carries on](docs/media/demo-office.en.gif)

Built on the open-source [pixel-agents](https://github.com/pixel-agents-hq/pixel-agents) (MIT): its web UI lives in `frontend/`, and its server was rewritten in Rust (`crates/server`), so the app runs without Node.js.

Supports macOS (Apple Silicon, M1 or later) and Windows 10/11 (64-bit).

The macOS build does not have these yet (their buttons and agent tools are not shown on macOS): computer use (`desktop_*`: desktop screenshots, mouse and keyboard, OCR), recording the built-in browser, the built-in browser's advanced controls (console and network logs, hover, key presses, drag, dialogs, file upload, device emulation), bringing a Claude running in another terminal to the front, and automatic location for the weather (pick a city instead).

> The app UI is in Traditional Chinese.

**▶ Watch the overview (under two minutes)**

https://github.com/user-attachments/assets/da44b80f-3295-4032-8d8d-53a159ef5dad

## Install

Open Claude Code (the Code tab in Claude Desktop, or `claude` in a terminal), paste this sentence, and it will download the latest version and walk you through the setup:

```
請讀 https://raw.githubusercontent.com/ChecheHuang/pixel-agents-app/main/INSTALL.html ，照裡面「給 Claude 的指示」幫我安裝工坊
```

(It reads: "Read this INSTALL.html and follow its *Instructions for Claude* to install 工坊 for me.")

You can also download an installer from [Releases](https://github.com/ChecheHuang/pixel-agents-app/releases). Detailed steps are in [`INSTALL.html`](INSTALL.html).

## Highlights

### A pixel office for all your agents

Every character in the office is one Claude agent. Click a character or its avatar card to jump into that agent's terminal. Cards show the agent's name and status, and a speech bubble tells you when an agent is done, asking a question, or waiting for a permission.

The office is alive: characters raise a hand (waiting for you), hold their head (something failed), mutter, stretch, pretend to be busy together or peek at a colleague; there are holiday decorations and a lights-off button. Everything can be switched off, and **▶ 看一下** in the settings previews it. While you look at a terminal or files, avatar cards still show moods, and there is an optional draggable office window.

### Make the characters yours

In the character roster, build one, ask Claude to draw one, or turn a local image into a pixel character (image conversion uses no tokens). Pick who shows up in the **＋** menu, change looks any time, give a folder its own character, shuffle everyone, and export a character to share.

![Characters cheer, drink coffee and gather on request, raise a hand when waiting, and change looks from a right click](docs/media/demo-characters.en.gif)

### Agents hand work to each other

When one finishes, press **🤝 交給…** (Hand to…) to send its result and a note from you to the next one. Agents can also ask each other directly; you confirm before a message is sent.

![The back-end agent hands its result to the front-end agent, and they ask each other questions](docs/media/demo-team.en.gif)

### One branch each, no overwriting

Run several agents on one project, each on its own branch (git worktree), then merge with one click. If there is a conflict, the merge is undone and the files are listed; nothing is resolved behind your back.

![Two agents edit the same file on their own branches, then merge into main](docs/media/demo-worktree.en.gif)

### A browser your agents can drive

Tabs are grouped by agent and keep your logged-in state; show the browser in its own window or in the right column. Agents operate them through MCP, in the background by default so they do not interrupt you. You can also box-select a region or pick a DOM element and send it to an agent together with your message. When a task needs the logins or extensions in your own Chrome, press 🔍 and choose **用我的 Chrome** (Use my Chrome).

![Claude testing a sign-in form by itself in the built-in browser](docs/media/demo-browser.en.gif)

### Carry on from your phone

On the same Wi-Fi, scan a QR code to see every agent on your phone. Tap one to chat with it; when it asks a question or needs a permission, the choices sit at the bottom of the screen.

![Approving a command on the phone, and the agent on the desktop carrying on](docs/media/demo-phone.en.gif)

### Turn Claude's page into a link

Share a page and people can read it and comment on it. Comments come back to you, and one click passes them to Claude. Stop sharing and the link stops working.

![Sharing a page, getting a comment, and Claude applying it](docs/media/demo-share.en.gif)

### More demos

<details>
<summary><b>Files and Git, like VS Code</b></summary>

Switch to **Files** or **Git** (press the lit button again to go back to the terminal). Browse a read-only file tree with syntax highlighting, Markdown/HTML/image/Word/Excel previews, and see changes, side-by-side diffs, commits, and a branch graph. Click a line number in a diff to leave a comment, then paste all comments into Claude at once. Drag files into the terminal to paste their paths. **🛡 Security check** in the Git panel asks the Claude you are looking at to review the current changes, look for XSS, or audit the whole repo; reports go to `.security-reports/` in that repo, which git ignores.

![Two repos in one folder: review a diff, commit, and open a Git Graph for each](docs/media/demo-git.en.gif)

</details>

<details>
<summary><b>Answer with HTML, and comment right on the page</b></summary>

Claude's interactive HTML pages open as tabs next to the terminal. Select a region, a panel, a table row, or some text on the page, add a typed or spoken note, and send it straight back to the agent.

![Commenting on a table in Claude's page, and Claude updating the page](docs/media/demo-html.en.gif)

</details>

<details>
<summary><b>Use other apps on your computer</b></summary>

Old apps with no web page and no API work too. Every step counts down first, and you can refuse at any time.

![Claude filling in and saving an order in a desktop app](docs/media/demo-desktop.en.gif)

</details>

<details>
<summary><b>Your phone as a camera Claude can see</b></summary>

Point your phone at a sketch, a device or a screen, and Claude can work from what it sees (the camera image in this clip is simulated).

![Turning a paper sketch into a web page](docs/media/demo-camera.en.gif)

</details>

<details>
<summary><b>Images pop up for comparison</b></summary>

Screenshots and generated images open right in the app. Compare before and after, and zoom in, without digging for files. When Claude makes an image, a thumbnail appears in the top-right corner (it does not cover the terminal); click it to enlarge. A batch shows a row of thumbnails to pick from, and Esc closes the panel at any time.

![Claude shows before and after screenshots of a redesign](docs/media/demo-images.en.gif)

</details>

## More features

- **Terminals**: a plain terminal (Git Bash on Windows, PowerShell as a fallback), multiple shell tabs and split panes, right-click to paste, voice input, backgrounds with weather effects.

  <img src="docs/media/terminal-background.jpg" alt="A terminal over a Mount Fuji photo background with falling cherry petals" width="560">

- **Command palette** (<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd>, <kbd>Cmd</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd> on Mac): every feature in one searchable list.

  <img src="docs/media/command-palette.png" alt="The command palette listing every action in one searchable list" width="480">

- **Git worktree launcher**: start an agent on its own branch so agents never overwrite each other, then merge back or discard from the avatar card. List ignored files such as `.env` in a `.worktreeinclude` file (same syntax as `.gitignore`) and they are copied into each new branch folder. You can also enter one setup command (e.g. `npm ci`) that runs before Claude opens; it is remembered on your computer only.

  <img src="docs/media/worktree.png" alt="Command palette entries that start Claude on its own worktree branch" width="480">

- **Usage limit at a glance**: an agent stopped by your plan's usage limit shows when the limit resets, so it does not look finished. Claude Code resumes it after the reset.
- **Phone remote** (same Wi-Fi): scan a QR code to watch agents, read the conversation, answer questions, approve permissions, and send messages. Off by default, LAN only, and the first phone to scan is bound to the session.

  <img src="docs/media/phone.png" alt="The phone remote page: one card per agent with a terminal button and a message box" width="260">

- **Phone camera**: let Claude grab a frame from your phone camera over WebRTC, peer to peer on your LAN. While it is on, the app keeps the last 30 seconds in memory, so Claude can also get a few seconds as one time-stamped contact sheet (`phone_camera_clip`) and catch things that flash by. You can also record a clip on the phone and send it to an agent.
- **Computer use** (top-right 🖥 switch): agents can list windows, take screenshots, read on-screen text, and click or type through `desktop_*` tools. Every action except screenshots shows a countdown toast first and you can reject it; one switch turns the whole thing off.

  <img src="docs/media/computer-use.png" alt="The Computer use panel: a master switch, a countdown note, and a box to hand a task to an agent" width="320">

- **Public URLs**: share an HTML page or forward a local port through a Cloudflare quick tunnel, no account needed.
- **BMAD roles**: the bundled role skills are installed for your user, and 🎭 at the bottom right of a terminal brings them into the current chat.
- **Folders**: **📂** opens an agent's folder in your file manager, you can browse a folder without starting an agent, and **＋** can pick any folder on the computer.
- **Git extras**: resolve merge conflicts, filter branches, search commits, fetch, and switch repos from the Git Graph.
- **Housekeeping**: search and pin past chats and pages, compact a chat, resume chats after a restart, one-click updates, export settings, drag to reorder toolbar buttons.
- **Away from the desk**: LINE remote control and push notifications (ntfy or LINE).
- **Claude Desktop link**: install the bundled MCP server so Claude Desktop can see each agent's status and read its terminal.
- **Screen recording** (Windows): record the built-in browser to MP4.
- **Low idle cost**: idle browser tabs are suspended, polling stops when the window is hidden, and there is a power-saving mode.
- 14 color themes (including light), page zoom, and system notifications.

  <img src="docs/media/appearance.png" alt="The appearance menu: color themes and photo backgrounds" width="240">

The full list is in the [Traditional Chinese README](README.md).

## How it works

After launch, the app runs the pixel-agents server inside its own process (a Rust port in `crates/server`; no Node.js at runtime) and the main window loads its web page, built from `frontend/`. Additional features are layered on top of that page with **initialization scripts**.

```
src/main.rs            window, menus, command registration, init script load order
src/*.js               features layered on the page (one file per topic)
src/git/, src/files/   Rust backend for Git and files (status, diff, graph, watching, syntax highlighting, Markdown)
src/pages.rs           HTML pages generated by Claude
src/browser.rs         built-in browser (child webviews over the main window)
src/bin/claude-shim.rs shim that lets "+" start a shell or Claude
src/bin/pixel-agents-mcp/  MCP server for Claude Desktop and agents
plugin/                Claude Code plugin loaded with every agent (hooks and skills)
capabilities/, permissions/  which Tauri commands the pages may call
```

Design choices:

- Heavy work lives in Rust (git parsing, side-by-side diffs, graph lane layout, syntax highlighting); the front end only renders.
- Front-end code favors pure functions, with side effects pushed to the outermost layer.
- Git access is read-only apart from a few fixed write actions, and uses `GIT_OPTIONAL_LOCKS=0` so it never interferes with your own git.
- Paths are always validated in Rust and cannot escape the working folder.

## Development

Requirements: Rust (stable) and Node.js 20+ (only to build the frontend in `frontend/`: `npm ci && npm run build`; dev builds read `frontend/dist`). Build the hook program once with `cargo build -p pixel-agents-server --bin pixel-agents-hook`. Packaging a release also needs Python 3 (`scripts/build-server-bundle.py`).

```bash
cargo build            # build
cargo test             # unit tests and tests against real git repos
cargo run              # dev build (on Windows, close any running pixel-agents-app.exe first or linking fails)
```

Inspect the UI over a remote debugging port (Windows, WebView2):

```powershell
$env:PIXEL_AGENTS_CDP_PORT = '9223'   # dev builds only
.\target\debug\pixel-agents-app.exe
# then connect CDP to a page at http://127.0.0.1:9223/json to run JS, take screenshots, and send mouse and keyboard events
```

## Packaging

- **Windows**: `bash scripts/build-windows.sh` produces an installer (NSIS) and a portable single exe into `dist-windows/`.
- **macOS**: GitHub Actions (`.github/workflows/build-macos.yml`) builds a dmg on a macOS runner (ad-hoc signed, no Apple developer certificate).

The version number lives in `tauri.conf.json` and `Cargo.toml`.

## License and notices

This project's code is MIT licensed (see [LICENSE](LICENSE)). Third-party components keep their own licenses:

- answer-me-with-html: MIT (`plugin/skills/answer-me-with-html/LICENSE`; the Bangers font is OFL).
- humanizer: MIT (https://github.com/blader/humanizer, `plugin/skills/humanizer/LICENSE`).
- deslop: Apache-2.0 (https://github.com/getsentry/skills, `plugin/skills/deslop/LICENSE`), unmodified.
- security-audit: MIT (https://github.com/cloudflare/security-audit-skill, `plugin/skills/security-audit/LICENSE`), pinned to commit `ff8913c`. Only the files that the diff review and the unit review need are included; `SKILL.md` has `disable-model-invocation: true` and a note about what was left out.
- xss-audit: MIT (https://github.com/songjianyang/xss-audit, `plugin/skills/xss-audit/LICENSE`), pinned to commit `1cd6fc2`; `SKILL.md` has `disable-model-invocation: true` added.
- html-to-image: MIT (https://github.com/bubkoo/html-to-image), in `src/vendor/`, license in `src/vendor/html-to-image.LICENSE`.
- BMAD role skills: MIT (`plugin/bmad/LICENSE-BMAD.txt`).
- The office UI in `frontend/` is derived from pixel-agents (https://github.com/pixel-agents-hq/pixel-agents, MIT; see `frontend/LICENSE` and `frontend/README.md`).
- Landscape background photos are from Unsplash ([license](https://unsplash.com/license)).
