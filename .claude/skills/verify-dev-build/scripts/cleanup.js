// 用法：node cleanup.js <工作目錄關鍵字> [--kill]
// 找出 ~/.claude/sessions/*.json 裡工作目錄含關鍵字的 Claude 程序（驗收開的測試 agent），加 --kill 就結束它們。
// 關鍵字要夠具體（例如暫存資料夾的名字），不然會誤殺使用者自己的 session
const fs = require('fs'); const os = require('os'); const path = require('path'); const { execSync } = require('child_process');
const [, , keyword, flag] = process.argv;
if (!keyword || keyword.length < 6) { console.error('關鍵字太短或沒給，為了避免誤殺請給具體的資料夾名'); process.exit(1); }
const dir = path.join(os.homedir(), '.claude', 'sessions');
const found = fs.readdirSync(dir).filter((f) => f.endsWith('.json')).flatMap((f) => {
  const info = JSON.parse(fs.readFileSync(path.join(dir, f), 'utf8'));
  return (info.cwd ?? '').includes(keyword) ? [{ pid: Number(f.replace('.json', '')), cwd: info.cwd }] : [];
});
found.forEach(({ pid, cwd }) => {
  console.log(pid, cwd);
  if (flag === '--kill') { try { execSync(`taskkill /PID ${pid} /F`, { stdio: 'ignore' }); console.log('  已結束'); } catch { console.log('  已不在'); } }
});
if (found.length === 0) console.log('沒有符合的程序');
