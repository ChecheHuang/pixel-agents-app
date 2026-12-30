// 節慶佈置：節日期間在辦公室的牆上掛燈串與掛飾（原創像素圖，畫法在 office-fun-calc.js 的 decorInstances）。
// 交給前端跟家具一起畫（officeState.decor），所以站在牆前的角色會擋住它、關燈時一起變暗，畫面沒變的時候也不花力氣；不會存進格局。
// 哪一天、哪個節日、開關都問 office-fun.js；換日、改格局靠 __paOnUiChange 發現（只比對幾個值）
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const CHECK_MS = 2000;
  const CHECK_IDLE_MS = 60_000;
  const calc = window.__paOfficeFunCalc;
  const shown = { office: null, tiles: null, festivalId: null };

  const sync = () => {
    const office = window.__pixelAgents?.getOffice()?.officeState;
    // 發布版的前端比這支腳本舊時沒有 decor
    if (!office?.decor) return;
    const festivalId = window.__paPowerSave?.isOn() ? null : window.__paOfficeFun.festivalNow();
    const layout = office.getLayout();
    // 改格局會換掉整個 tiles 陣列
    if (shown.office === office && shown.tiles === layout.tiles && shown.festivalId === festivalId) return;
    Object.assign(shown, { office, tiles: layout.tiles, festivalId });
    office.decor = festivalId ? calc.decorInstances({ festivalId, layout }) : [];
  };

  window.__paOnUiChange({ task: sync, pollMs: CHECK_MS, idleMs: CHECK_IDLE_MS });
  window.__paOfficeFun.onChange(sync);
  window.__paPowerSave?.onChange(sync);
})();
