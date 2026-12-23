// 用法：node key.js <agentId> <按鍵字串>（直接寫進 agent 終端機，不按 Enter；用在選單）
const fs = require('fs'); const os = require('os');
const [, , agentId, data] = process.argv;
const token = fs.readFileSync(os.homedir() + '/.pixel-agents/standalone-token', 'utf8').trim();
const ws = new WebSocket(`ws://127.0.0.1:${process.env.PIXEL_AGENTS_APP_PORT ?? 3199}/terminal/${agentId}?token=${token}`);
ws.onmessage = () => { ws.send(JSON.stringify({ type: 'input', data: JSON.parse(`"${data}"`) })); setTimeout(() => { ws.close(); process.exit(0); }, 400); };
ws.onerror = (e) => { console.error('連線失敗', e.message); process.exit(1); };
