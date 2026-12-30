import { afterEach, describe, expect, it } from 'vitest';

import { POSE_COLORS, TURN_FAILED_POSE_SEC } from '../src/constants.js';
import { armColorsOf, armSprite, poseOf } from '../src/office/engine/characterPoses.js';
import { OfficeState } from '../src/office/engine/officeState.js';
import { turnLightsOff, turnLightsOn } from '../src/office/lights.js';
import type { MotionKind, SpriteData } from '../src/office/types.js';

const FRAME_SEC = 0.1;
const SKIN = POSE_COLORS.heart;
const SLEEVE = POSE_COLORS.note;
const blank: SpriteData = Array.from({ length: 32 }, () => new Array<string>(16).fill(''));
/** 臉是膚色、上臂是袖子色，周圍一圈黑色描邊。 */
const front: SpriteData = blank.map((row, y) =>
  row.map((_, x) => {
    if (y >= 14 && y <= 18 && x >= 5 && x <= 10) return x % 5 === 0 ? POSE_COLORS.outline : SKIN;
    if (y >= 19 && y <= 21 && x >= 2 && x <= 4) return SLEEVE;
    return '';
  }),
);

function officeWithIdleAgent() {
  const office = new OfficeState();
  office.addAgent(1, 0, 0, undefined, true);
  office.setAgentActive(1, false);
  const ch = office.characters.get(1)!;
  ch.state = 'idle';
  ch.wanderTimer = 1000;
  return { office, ch };
}

afterEach(turnLightsOn);

describe('出事反應', () => {
  it('問問題或等權限時舉手，回答完就放下', () => {
    const { office, ch } = officeWithIdleAgent();
    office.setAgentActive(1, true);
    office.agentTools = { 1: [{ toolId: 'a', status: '等你回答', done: false }] };
    office.update(FRAME_SEC);
    expect(ch.gesture).toBe('raiseHand');
    office.agentTools = { 1: [{ toolId: 'a', status: '等你回答', done: true }] };
    office.update(FRAME_SEC);
    expect(ch.gesture).toBeNull();
    office.agentTools = {};
    office.showPermissionBubble(1);
    office.update(FRAME_SEC);
    expect(ch.gesture).toBe('raiseHand');
  });

  it('最後的指令失敗就抱頭，開始工作或過一段時間就放下；等使用者優先', () => {
    const { office, ch } = officeWithIdleAgent();
    office.setTurnFailed(1, true);
    office.update(FRAME_SEC);
    expect(ch.gesture).toBe('holdHead');
    office.showPermissionBubble(1);
    office.update(FRAME_SEC);
    expect(ch.gesture).toBe('raiseHand');
    office.clearPermissionBubble(1);
    office.setAgentActive(1, true);
    office.update(FRAME_SEC);
    expect(ch.gesture).toBeNull();

    office.setAgentActive(1, false);
    office.setTurnFailed(1, true);
    office.update(TURN_FAILED_POSE_SEC + 1);
    expect(ch.gesture).toBeNull();
  });

  it('省電模式不擺姿勢', () => {
    const { office, ch } = officeWithIdleAgent();
    office.showPermissionBubble(1);
    office.isPoseless = true;
    office.update(FRAME_SEC);
    expect(ch.gesture).toBeNull();
    expect(office.playMotion(1, 'hop')).toBe(false);
  });
});

describe('閒著的小動作', () => {
  it('演完自己停，之後沒有姿勢', () => {
    const { office, ch } = officeWithIdleAgent();
    expect(poseOf(ch, front)).toBeNull();
    expect(office.playMotion(1, 'hop')).toBe(true);
    expect(office.playMotion(1, 'heart')).toBe(false);
    office.update(FRAME_SEC);
    expect(poseOf(ch, front)).not.toBeNull();
    for (let i = 0; i < 10; i++) office.update(FRAME_SEC);
    expect(ch.motion).toBeNull();
    expect(poseOf(ch, front)).toBeNull();
  });

  it('工作中、抱頭、關燈時不做；做到一半開始工作或關燈就停', () => {
    const { office, ch } = officeWithIdleAgent();
    office.setAgentActive(1, true);
    expect(office.playMotion(1, 'hop')).toBe(false);
    office.setAgentActive(1, false);
    office.setTurnFailed(1, true);
    expect(office.playMotion(1, 'hop')).toBe(false);
    office.setTurnFailed(1, false);

    expect(office.playMotion(1, 'coffee')).toBe(true);
    turnLightsOff();
    office.update(FRAME_SEC);
    expect(ch.motion).toBeNull();
    expect(office.playMotion(1, 'coffee')).toBe(false);
    turnLightsOn();

    expect(office.playMotion(1, 'coffee')).toBe(true);
    office.setAgentActive(1, true);
    office.update(FRAME_SEC);
    expect(ch.motion).toBeNull();
  });

  it('每一種動作從頭到尾的數值都畫得出來', () => {
    const { ch } = officeWithIdleAgent();
    const kinds: MotionKind[] = [
      'stretch',
      'yawn',
      'coffee',
      'lookAround',
      'hop',
      'cheer',
      'heart',
      'note',
    ];
    for (const kind of kinds) {
      for (let elapsedSec = 0; elapsedSec < 3; elapsedSec += FRAME_SEC) {
        const pose = poseOf({ ...ch, motion: { kind, elapsedSec } }, front)!;
        expect(Math.abs(pose.scaleX - 1), kind).toBeLessThan(0.15);
        expect(Math.abs(pose.scaleY - 1), kind).toBeLessThan(0.15);
        for (const prop of pose.props) {
          expect(new Set(prop.sprite.map((row) => row.length)).size, kind).toBe(1);
        }
      }
    }
  });
});

describe('手臂', () => {
  it('膚色與袖子顏色取自角色的圖，不會取到描邊；取不到就用預設', () => {
    expect(armColorsOf(front)).toEqual({ skin: SKIN, sleeve: SLEEVE });
    expect(armColorsOf(blank)).toEqual({
      skin: expect.stringMatching(/^#/),
      sleeve: expect.stringMatching(/^#/),
    });
  });

  it('舉一隻手只畫右邊，抱頭左右對稱', () => {
    const colors = { skin: SKIN, sleeve: SLEEVE };
    const raised = armSprite('raiseOne', colors);
    expect(raised.every((row) => row.slice(0, 12).every((cell) => cell === ''))).toBe(true);
    const held = armSprite('holdHead', colors);
    expect(held).toEqual(held.map((row) => [...row].reverse()));
  });
});
