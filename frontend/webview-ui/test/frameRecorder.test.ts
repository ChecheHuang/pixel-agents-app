/**
 * 辦公室的畫布只在畫面真的變了才畫（frameRecorder.ts），overlay 只在讀到的東西變了才重新 render
 * （overlayInputs.ts）。
 *
 * Run with: npm test
 */

import assert from 'node:assert/strict';

import { test } from 'vitest';

import { SEAT_OWN_COLOR } from '../src/constants.js';
import { overlayInputs, sameInputs } from '../src/office/components/overlayInputs.js';
import { FrameRecorder } from '../src/office/engine/frameRecorder.js';
import { OfficeState } from '../src/office/engine/officeState.js';
import type { OfficeLayout } from '../src/office/types.js';
import { TileType } from '../src/office/types.js';

/** 把每個呼叫與屬性設定照順序記成文字的假 context。 */
function fakeContext(): { ctx: CanvasRenderingContext2D; calls: string[] } {
  const calls: string[] = [];
  const ctx = new Proxy(
    {},
    {
      get:
        (_target, name) =>
        (...args: unknown[]) =>
          calls.push(`${String(name)}(${args.join(',')})`),
      set: (_target, name, value) => {
        calls.push(`${String(name)}=${String(value)}`);
        return true;
      },
    },
  ) as CanvasRenderingContext2D;
  return { ctx, calls };
}

const sprite = { id: 'sprite' } as unknown as HTMLCanvasElement;

function drawScene(recorder: FrameRecorder, x: number): void {
  recorder.begin();
  recorder.clearRect(0, 0, 100, 50);
  recorder.fillStyle = SEAT_OWN_COLOR;
  recorder.fillRect(1, 2, 3, 4);
  recorder.save();
  recorder.globalAlpha = 0.5;
  recorder.translate(10, 0);
  recorder.scale(-1, 1);
  recorder.drawImage(sprite, x, 7);
  recorder.restore();
  recorder.font = 'bold 10px x';
  recorder.fillText('A 區', 5, 6);
}

test('第一格照記下來的順序畫出去', () => {
  const recorder = new FrameRecorder();
  const { ctx, calls } = fakeContext();
  drawScene(recorder, 3);
  assert.equal(recorder.flush(ctx), true);
  assert.deepEqual(calls, [
    'clearRect(0,0,100,50)',
    `fillStyle=${SEAT_OWN_COLOR}`,
    'fillRect(1,2,3,4)',
    'save()',
    'globalAlpha=0.5',
    'translate(10,0)',
    'scale(-1,1)',
    'drawImage([object Object],3,7)',
    'restore()',
    'font=bold 10px x',
    'fillText(A 區,5,6)',
  ]);
});

test('跟上一格一樣就不碰畫布，不一樣才畫', () => {
  const recorder = new FrameRecorder();
  const { ctx, calls } = fakeContext();
  drawScene(recorder, 3);
  recorder.flush(ctx);
  const drawnOnce = calls.length;

  drawScene(recorder, 3);
  assert.equal(recorder.flush(ctx), false);
  assert.equal(calls.length, drawnOnce);

  drawScene(recorder, 4);
  assert.equal(recorder.flush(ctx), true);
  assert.equal(calls.length, drawnOnce * 2);
  assert.ok(calls.includes('drawImage([object Object],4,7)'));

  // 變回前一格的樣子也算變了：比的是畫布上現在那一格。
  drawScene(recorder, 3);
  assert.equal(recorder.flush(ctx), true);
});

test('畫布被清掉之後，一樣的畫面也要重畫', () => {
  const recorder = new FrameRecorder();
  const { ctx, calls } = fakeContext();
  drawScene(recorder, 3);
  recorder.flush(ctx);
  recorder.invalidate();
  drawScene(recorder, 3);
  assert.equal(recorder.flush(ctx), true);
  assert.equal(calls.length, 22);
});

function office(): OfficeState {
  const layout: OfficeLayout = {
    version: 1,
    cols: 10,
    rows: 8,
    tiles: new Array<TileType>(80).fill(TileType.FLOOR_1),
    furniture: [],
  };
  const os = new OfficeState(layout);
  os.addAgent(1, undefined, undefined, undefined, true);
  return os;
}

function inputsOf(os: OfficeState, pan = { x: 0, y: 0 }): unknown[] {
  return overlayInputs({
    characters: os.characters.values(),
    selectedAgentId: os.selectedAgentId,
    hoveredAgentId: os.hoveredAgentId,
    layout: os.getLayout(),
    container: { width: 800, height: 600 },
    pan,
    dpr: 1,
  });
}

test('overlay：沒有東西變就判定相同', () => {
  const os = office();
  assert.ok(sameInputs(inputsOf(os), inputsOf(os)));
});

test('overlay：角色的位置、泡泡、context、選取或鏡頭變了就判定不同', () => {
  const os = office();
  const ch = os.characters.get(1)!;
  const changes: Array<() => void> = [
    () => (ch.x += 1),
    () => os.showPermissionBubble(1),
    () => os.setAgentContext(1, 1000, 200000),
    () => (os.selectedAgentId = 1),
    () => (os.hoveredAgentId = 1),
    () => (ch.directoryName = 'repo'),
    () => os.addAgent(2, undefined, undefined, undefined, true),
  ];
  for (const change of changes) {
    const before = inputsOf(os);
    change();
    assert.equal(sameInputs(before, inputsOf(os)), false, String(change));
  }
  assert.equal(sameInputs(inputsOf(os), inputsOf(os, { x: 5, y: 0 })), false);
});

test('overlay：完成的勾勾只有在淡出時才每一格都變', () => {
  const os = office();
  const ch = os.characters.get(1)!;
  os.showWaitingBubble(1, false);
  const before = inputsOf(os);
  ch.bubbleTimer -= 0.016;
  assert.ok(sameInputs(before, inputsOf(os)), '還沒開始淡出');
  ch.bubbleTimer = 0.2;
  const fading = inputsOf(os);
  ch.bubbleTimer -= 0.016;
  assert.equal(sameInputs(fading, inputsOf(os)), false);
});
