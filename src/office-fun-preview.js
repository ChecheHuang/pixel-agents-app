// 「辦公室互動設定」每一項的「▶ 看一下」：在視窗右側的小舞台用示範小人演，不用開 agent。
// 辦公室裡的動作、打字特效由前端畫（createPreviewStage）；頭像表情與摸頭用 avatar-mood.js 的同一套圖。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const DEMO_MS = 14_000;
  const PREVIEW_FESTIVAL = 'lunarNewYear';

  const fun = () => window.__paOfficeFun;
  const calc = () => window.__paOfficeFunCalc;
  const state = { stage: null, restore: null, timer: null };

  const idleLine = () => calc().linesOf({ settings: fun().settings(), id: 'idle' })[0];
  // 名字 → 舞台要演的段落與一句說明
  const DEMOS = {
    hands: { caption: '打字時，角色卡上的小手跟著敲', demo: () => ({ kind: 'hands' }) },
    flames: { caption: '打字時，輸入框上緣的特效', demo: ({ effect }) => ({ kind: 'typing', effect }) },
    reactions: { caption: '等你回答時舉手，出事時抱頭', demo: () => ({ kind: 'reactions' }) },
    lightSwitch: { caption: '按燈下班：辦公室暗下來', demo: () => ({ kind: 'lights' }) },
    chatter: { caption: '閒著的時候偶爾講一句', demo: () => ({ kind: 'chatter', line: idleLine() ?? '（這一類沒有台詞）' }) },
    motions: { caption: '伸懶腰、喝咖啡、跳一下', demo: () => ({ kind: 'motions' }) },
    pretendBusy: { caption: '兩個閒著的湊在一起裝忙', demo: () => ({ kind: 'busy' }) },
    peeking: { caption: '偷看正在忙的同事', demo: () => ({ kind: 'peek' }) },
    festival: {
      caption: '節日期間牆上的佈置（這是過年）',
      demo: ({ layout }) => ({ kind: 'festival', decor: calc().decorInstances({ festivalId: PREVIEW_FESTIVAL, layout }) }),
    },
    avatarMood: { caption: '終端機頭像：做完笑、出錯流汗、等你就舉手', avatar: 'mood' },
    petting: { caption: '點頭像摸摸牠（自己點點看）', avatar: 'pet' },
  };

  const stop = () => {
    clearTimeout(state.timer);
    state.stage?.stop();
    state.restore?.();
    Object.assign(state, { stage: null, restore: null, timer: null });
  };

  // 在 screen 裡演一段；回傳一句說明或演不了的原因
  const play = ({ name, screen, effect }) => {
    stop();
    const item = DEMOS[name];
    const stage = window.__pixelAgents?.createPreviewStage?.(screen);
    if (!stage) return '辦公室還沒準備好，稍等一下再按。';
    // 關著的項目前端不會畫：演的期間暫時打開
    if (!fun().isOn(name)) {
      fun().setSwitch({ name, isOn: true });
      state.restore = () => fun().setSwitch({ name, isOn: false });
    }
    state.stage = stage;
    state.timer = setTimeout(stop, DEMO_MS);
    if (item.avatar) {
      window.__paAvatarMood.demo({ container: screen, avatar: stage.mugshot(), kind: item.avatar });
      return item.caption;
    }
    return stage.play(item.demo({ effect, layout: stage.layout })) ? item.caption : '這段演不出來（示範房間載入失敗？）。';
  };

  window.__paOfficeFunPreview = Object.freeze({ play, stop });
})();
