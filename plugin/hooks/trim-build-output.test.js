// 執行：node --test plugin/hooks/trim-build-output.test.js
const test = require('node:test');
const assert = require('node:assert');
const { trimmedCommand } = require('./trim-build-output.js');

test('單純的 cargo 指令會加上 tail 與 pipefail', () => {
  assert.strictEqual(trimmedCommand('cargo build'), 'set -o pipefail; cargo build 2>&1 | tail -n 100');
  assert.strictEqual(trimmedCommand('cargo test --release foo'), 'set -o pipefail; cargo test --release foo 2>&1 | tail -n 100');
});

test('有 cd 前綴也會改', () => {
  assert.strictEqual(trimmedCommand('cd /c/work/app && cargo check'), 'set -o pipefail; cd /c/work/app && cargo check 2>&1 | tail -n 100');
});

test('已有管線、重導向、串接或其他指令一律不動', () => {
  for (const command of ['cargo build | tail -5', 'cargo build 2>&1', 'cargo build && cargo test', 'cargo run', 'ls', 'echo $(cargo build)']) {
    assert.strictEqual(trimmedCommand(command), null, command);
  }
});

test('非字串輸入回 null', () => {
  assert.strictEqual(trimmedCommand(undefined), null);
});
