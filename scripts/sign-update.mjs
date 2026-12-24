// 一鍵更新的簽章（驗證端是 src/self_update.rs）。
//   node scripts/sign-update.mjs --generate              產生金鑰：私鑰放使用者資料夾（不進 repo），公鑰寫進 src/update-key.pub
//   node scripts/sign-update.mjs <免安裝版.exe 或 .dmg> <版本號>  產生 <檔案>.sig，發布時一起上傳
// 私鑰來源：環境變數 GONGFANG_UPDATE_KEY（PEM 內容，給 GitHub Actions 用），沒有就讀 KEY_FILE。
// 私鑰弄丟就不能再推更新給已經發出去的版本；外流的話別人能發出工坊願意裝的更新。
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign, verify } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const KEY_FILE = join(homedir(), '.gongfang', 'update-signing-key.pem');
const PUBLIC_KEY_FILE = join(dirname(fileURLToPath(import.meta.url)), '..', 'src', 'update-key.pub');
// 跟 self_update.rs 的 SIGNED_PURPOSE 一樣
const SIGNED_PURPOSE = 'gongfang-update-v1';
const RAW_KEY_BYTES = 32;

// SPKI DER 的最後 32 個位元組就是 Ed25519 公鑰本身
const rawPublicKey = (privateKey) => createPublicKey(privateKey).export({ type: 'spki', format: 'der' }).subarray(-RAW_KEY_BYTES).toString('base64');

const generate = () => {
  if (existsSync(KEY_FILE)) throw new Error(`已經有私鑰了，不覆蓋：${KEY_FILE}`);
  const { privateKey } = generateKeyPairSync('ed25519');
  mkdirSync(dirname(KEY_FILE), { recursive: true });
  writeFileSync(KEY_FILE, privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600, flag: 'wx' });
  writeFileSync(PUBLIC_KEY_FILE, `${rawPublicKey(privateKey)}\n`);
  console.log(`私鑰：${KEY_FILE}\n公鑰：${PUBLIC_KEY_FILE}`);
};

const signFile = ({ file, version }) => {
  if (!/^\d+\.\d+\.\d+$/.test(version ?? '')) throw new Error(`版本號格式不對：${version}`);
  const privateKey = createPrivateKey(process.env.GONGFANG_UPDATE_KEY || readFileSync(KEY_FILE));
  if (rawPublicKey(privateKey) !== readFileSync(PUBLIC_KEY_FILE, 'utf8').trim()) throw new Error('私鑰跟 src/update-key.pub 不是同一組：這樣簽出來的更新沒有人裝得起來');
  const sha256 = createHash('sha256').update(readFileSync(file)).digest('hex');
  const message = Buffer.from(`${SIGNED_PURPOSE}\n${version}\n${sha256}\n`);
  const signature = sign(null, message, privateKey);
  if (!verify(null, message, createPublicKey(privateKey), signature)) throw new Error('簽章自我檢查沒過');
  writeFileSync(`${file}.sig`, `${JSON.stringify({ version, sha256, signature: signature.toString('base64') })}\n`);
  console.log(`已簽章：${file}.sig`);
};

const [first, version] = process.argv.slice(2);
if (first === '--generate') generate();
else if (first) signFile({ file: first, version });
else throw new Error('用法：node scripts/sign-update.mjs --generate ｜ <免安裝版.exe 或 .dmg> <版本號>');
