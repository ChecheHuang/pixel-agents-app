import { describe, expect, it } from 'vitest';

import type { AgentActivityInputs } from '../src/office/agentActivity.js';
import { activityTextOf, usageLimitText } from '../src/office/agentActivity.js';
import type { ToolActivity } from '../src/office/types.js';

const tool = (status: string, over: Partial<ToolActivity> = {}): ToolActivity => ({
  toolId: status,
  status,
  done: false,
  ...over,
});
const label = (over: Partial<AgentActivityInputs>) =>
  activityTextOf({ tools: [], bubbleType: null, isActive: false, ...over });

describe('usageLimitText', () => {
  const now = new Date(2026, 11, 24, 9, 0);
  const at = (...parts: [number, number, number, number, number]) =>
    new Date(...parts).getTime() / 1000;

  it('今天重置只寫時間，別天帶日期，不知道就不寫', () => {
    expect(usageLimitText({ resetsAt: at(2026, 11, 24, 15, 5), now })).toBe('等額度重置 15:05');
    expect(usageLimitText({ resetsAt: at(2026, 11, 26, 8, 0), now })).toBe(
      '等額度重置 12/26 08:00',
    );
    expect(usageLimitText({ now })).toBe('等額度重置');
  });
});

describe('activityTextOf', () => {
  it('沒事做是閒置，這一輪還沒結束是思考中', () => {
    expect(label({})).toBe('閒置');
    expect(label({ isActive: true })).toBe('思考中');
  });

  it('問問題不寫成等待核准，即使同時有權限通知', () => {
    const asking = [tool('等你回答', { permissionWait: true })];
    expect(label({ isActive: true, tools: asking, bubbleType: 'permission' })).toBe('等你回答');
    const plan = [tool('使用 ExitPlanMode', { permissionWait: true })];
    expect(label({ isActive: true, tools: plan, bubbleType: 'permission' })).toBe('等你核准計畫');
  });

  it('等核准權限', () => {
    const running = [tool('執行：ls', { permissionWait: true })];
    expect(label({ isActive: true, tools: running, bubbleType: 'permission' })).toBe('等待核准');
    expect(label({ isActive: true, bubbleType: 'permission' })).toBe('等待核准');
  });

  it('回答之後立刻不再等，過期的權限泡泡不算', () => {
    const answered = [tool('等你回答', { done: true, permissionWait: true })];
    expect(label({ isActive: true, tools: answered, bubbleType: 'permission' })).toBe('思考中');
    expect(label({ isActive: true, tools: [tool('執行：ls')] })).toBe('執行：ls');
  });

  it('兩個工具之間沿用上一個工具的文字，這一輪結束就是閒置', () => {
    const done = [tool('讀取 a.ts', { done: true })];
    expect(label({ isActive: true, tools: done })).toBe('讀取 a.ts');
    expect(label({ tools: done })).toBe('閒置');
  });
});
