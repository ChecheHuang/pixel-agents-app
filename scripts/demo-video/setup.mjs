// 建假專案與示範用家目錄（可重跑；只動 C:/demo 底下）
import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync, rmSync, writeFileSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';

const ROOT = 'C:/demo';
const HOME = `${ROOT}/home`;
const git = (dir, ...args) => execFileSync('git', ['-C', dir, ...args], { stdio: 'pipe' });
const write = (file, text) => { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, text); };
const commit = (dir, message, date) => {
  git(dir, 'add', '-A');
  execFileSync('git', ['-C', dir, 'commit', '-q', '-m', message], { env: { ...process.env, GIT_AUTHOR_DATE: date, GIT_COMMITTER_DATE: date }, stdio: 'pipe' });
};
const repo = (path) => {
  const dir = `${ROOT}/${path}`;
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  git(dir, 'init', '-q', '-b', 'main');
  for (const [key, value] of [['user.name', 'Demo'], ['user.email', 'demo@example.com'], ['core.autocrlf', 'false']]) git(dir, 'config', key, value);
  return dir;
};

const LOGIN_HTML = `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Shop – Sign in</title><link rel="stylesheet" href="style.css"></head>
<body><main>
  <h1>Welcome back</h1>
  <form id="login">
    <label>Email<input id="email" type="email" autocomplete="off"></label>
    <label>Password<input id="password" type="password" autocomplete="off"></label>
    <button type="submit">Sign in</button>
    <p id="message" role="status"></p>
  </form>
</main><script src="app.js"></script></body></html>
`;
const STYLE = `body { margin: 0; font: 18px system-ui, sans-serif; background: #f4f5fb; color: #23243a; }
main { max-width: 380px; margin: 48px auto; padding: 32px; background: #fff; border-radius: 16px; box-shadow: 0 8px 30px #0002; }
h1 { margin: 0 0 20px; font-size: 28px; }
label { display: block; margin-bottom: 16px; font-weight: 600; }
input { display: block; width: 100%; box-sizing: border-box; margin-top: 6px; padding: 12px; font: inherit; border: 2px solid #d5d7e6; border-radius: 10px; }
button { width: 100%; padding: 13px; font: inherit; font-weight: 700; color: #fff; background: #5b4bff; border: 0; border-radius: 10px; }
#message { min-height: 1.4em; margin: 16px 0 0; font-weight: 600; }
#message.ok { color: #14804a; } #message.error { color: #c4352f; }
`;
const APP = `const form = document.getElementById('login');
const message = document.getElementById('message');

form.addEventListener('submit', (event) => {
  event.preventDefault();
  const email = document.getElementById('email').value.trim();
  const password = document.getElementById('password').value;
  if (!email || !password) return show({ text: 'Please fill in both fields.', isError: true });
  show({ text: 'Signed in as ' + email, isError: false });
});

function show({ text, isError }) {
  message.textContent = text;
  message.className = isError ? 'error' : 'ok';
}
`;

// 其他影片留下的設定（手機那支把 shop 設成每次都要同意）
rmSync(`${ROOT}/shop/.claude`, { recursive: true, force: true });
const shop = repo('shop/web');
write(`${shop}/index.html`, LOGIN_HTML); write(`${shop}/style.css`, STYLE);
write(`${shop}/app.js`, APP.replace("  if (!email || !password) return show({ text: 'Please fill in both fields.', isError: true });\n", ''));
write(`${shop}/README.md`, '# web\n\nThe shop front end.\n');
commit(shop, 'Sign-in page', '2026-12-20T10:00:00+0800');
write(`${shop}/README.md`, '# web\n\nThe shop front end. Open `index.html` to try it.\n');
commit(shop, 'Explain how to run it', '2026-12-21T09:30:00+0800');
git(shop, 'checkout', '-q', '-b', 'feature/theme');
write(`${shop}/theme.css`, ':root { --accent: #5b4bff; }\n');
commit(shop, 'Add theme colors', '2026-12-21T15:00:00+0800');
git(shop, 'checkout', '-q', 'main');
write(`${shop}/package.json`, '{ "name": "web", "private": true }\n');
commit(shop, 'Add package.json', '2026-12-22T11:00:00+0800');
git(shop, 'merge', '-q', '--no-ff', '-m', 'Merge feature/theme', 'feature/theme');
write(`${shop}/app.js`, APP);

const api = repo('shop/api');
const SERVER = (limit) => `const http = require('node:http');

const orders = [];
${limit ? 'const MAX_ORDERS = 100;\n' : ''}
http.createServer((request, response) => {
  if (request.url === '/orders') {
    response.end(JSON.stringify(orders${limit ? '.slice(-MAX_ORDERS)' : ''}));
    return;
  }
  response.statusCode = 404;
  response.end();
}).listen(4000);
`;
write(`${api}/server.js`, SERVER(false)); write(`${api}/README.md`, '# api\n\nOrders API.\n');
commit(api, 'Orders endpoint', '2026-12-20T12:00:00+0800');
write(`${api}/package.json`, '{ "name": "api", "private": true }\n');
commit(api, 'Add package.json', '2026-12-22T14:00:00+0800');
write(`${api}/server.js`, SERVER(true));

for (const [name, text] of [['blog', '# blog\n\nA small static blog.\n'], ['notes', '# notes\n\nA notes app.\n'], ['weather', '# weather\n\nA weather widget.\n']]) {
  const dir = repo(name);
  write(`${dir}/README.md`, text);
  write(`${dir}/index.html`, `<!doctype html><title>${name}</title><h1>${name}</h1>\n`);
  commit(dir, `Start ${name}`, '2026-12-19T10:00:00+0800');
}

// Claude：跳過初次設定、信任示範資料夾
const folders = ['shop', 'shop/web', 'shop/api', 'blog', 'notes', 'weather', 'home'].map((path) => `${ROOT}/${path}`);
const trusted = { hasTrustDialogAccepted: true, hasCompletedProjectOnboarding: true, projectOnboardingSeenCount: 9 };
write(`${HOME}/.claude.json`, JSON.stringify({ hasCompletedOnboarding: true, lastOnboardingVersion: '2.1.333', theme: 'dark', numStartups: 20, projects: Object.fromEntries(folders.map((path) => [path, trusted])) }, null, 2));
// Claude 要能讀工坊存的截圖（電腦操作、手機取景），不要錄到一半停下來問
const claudeSettings = `${HOME}/.claude/settings.json`;
const saved = existsSync(claudeSettings) ? JSON.parse(readFileSync(claudeSettings, 'utf8')) : { theme: 'dark', spinnerTipsEnabled: false };
write(claudeSettings, JSON.stringify({ ...saved, permissions: { ...saved.permissions, additionalDirectories: [`${HOME}/AppData/Local/pixel-agents-app`] } }, null, 2));
const directories = [['shop', 'shop', '工作'], ['web', 'shop/web', '工作'], ['api', 'shop/api', '工作'], ['blog', 'blog', '個人'], ['notes', 'notes', '個人'], ['weather', 'weather', '個人']];
const path = (name) => join('C:\\demo', ...name.split('/'));
write(`${HOME}/.pixel-agents/config.json`, JSON.stringify({ standalone: { showHostDirectories: false, watchAllSessions: false }, directories: directories.map(([name, dir]) => ({ name, path: path(dir) })), directoryTags: Object.fromEntries(directories.map(([, dir, tag]) => [path(dir), [tag]])) }, null, 2));
console.log('示範環境好了');
