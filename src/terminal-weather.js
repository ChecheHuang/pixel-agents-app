// 終端機背景的天氣動畫（下雪、下雨、雷雨、霧、雲、櫻花、落葉、泡泡、螢火蟲、流星），像素風的小方塊。
// attach 的 intensity 是密度倍數（即時天氣用：毛毛雨稀、大雨密，見 weather.rs）；有 decorate 的特效另外畫整張畫布的效果（雷雨的閃電）。
// 由 terminal-bg.js 依每個 agent 的設定呼叫 attach；畫在背景層裡（文字底下），密度和透明度刻意壓低，不搶文字。
// 只有一個 requestAnimationFrame 迴圈；畫布不在畫面上（寬度 0）或視窗隱藏時不畫，沒有任何天氣時整個迴圈停掉。
(() => {
  if (location.hostname !== '127.0.0.1') return;

  const CANVAS_CLASS = 'pa-term-weather';
  // 一格像素方塊的大小（CSS px）；跟 pixel-agents 的像素風一致
  const PIXEL = 2;
  // 分頁切走再回來時 dt 會很大，限制單幀最多推進這麼久，粒子才不會瞬移
  const MAX_FRAME_SEC = 0.05;
  const MS_PER_SEC = 1000;
  // 密度：每多少平方 CSS px 一個粒子；上限避免超大視窗太耗效能
  const MAX_PARTICLES = 260;

  const between = ({ min, max }) => min + Math.random() * (max - min);
  const pick = (list) => list[Math.floor(Math.random() * list.length)];
  // 系統設定了「減少動態效果」：閃電不閃
  const prefersReducedMotion = () => window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
  // 像素雲的形狀（X＝一格）
  const CLOUD_SHAPE = ['...XXX....', '.XXXXXXX..', 'XXXXXXXXXX', '.XXXXXXXX.'];
  // 雷雨：兩次閃電之間隔幾秒、一次閃多久；閃的時候亮兩下
  const LIGHTNING_GAP = { min: 5, max: 14 };
  const LIGHTNING_SEC = 0.35;
  const LIGHTNING_ALPHA = 0.2;
  const isLightningOn = (elapsed) => elapsed < 0.08 || (elapsed > 0.15 && elapsed < 0.24);

  const square = ({ ctx, x, y, size, color, alpha }) => {
    ctx.globalAlpha = alpha;
    ctx.fillStyle = color;
    ctx.fillRect(Math.round(x / PIXEL) * PIXEL, Math.round(y / PIXEL) * PIXEL, size, size);
  };

  // 每種效果：area 是每個粒子分到的面積、spawn 建立粒子（atTop＝從上方進場）、step 推進、draw 畫出；
  // decorate（可選）畫整張畫布的效果，回傳下一格要記住的狀態
  const RAIN = {
    id: 'rain',
    label: '下雨',
    icon: '☂',
    area: 7000,
    spawn: ({ w, h, atTop }) => ({
      x: between({ min: 0, max: w * 1.2 }),
      y: atTop ? between({ min: -40, max: -10 }) : between({ min: 0, max: h }),
      vy: between({ min: 420, max: 650 }),
      length: pick([4, 5, 6]),
      alpha: between({ min: 0.3, max: 0.55 }),
    }),
    // 往左下斜
    step: ({ p, dt }) => ({ ...p, x: p.x - p.vy * 0.18 * dt, y: p.y + p.vy * dt }),
    isGone: ({ p, h }) => p.y > h + 20,
    draw: ({ ctx, p }) =>
      Array.from({ length: p.length }).forEach((_, i) =>
        square({ ctx, x: p.x + i * PIXEL * 0.36, y: p.y - i * PIXEL * 2, size: PIXEL, color: '#a8c8ff', alpha: p.alpha * (1 - i / p.length / 2) }),
      ),
  };
  const EFFECTS = [
    {
      id: 'snow',
      label: '下雪',
      icon: '❄',
      area: 9000,
      spawn: ({ w, h, atTop }) => ({
        x: between({ min: 0, max: w }),
        y: atTop ? -PIXEL * 3 : between({ min: 0, max: h }),
        vy: between({ min: 18, max: 45 }),
        sway: between({ min: 8, max: 22 }),
        phase: between({ min: 0, max: Math.PI * 2 }),
        size: pick([PIXEL, PIXEL, PIXEL * 2]),
        alpha: between({ min: 0.45, max: 0.85 }),
      }),
      step: ({ p, dt }) => ({ ...p, y: p.y + p.vy * dt, phase: p.phase + dt * 1.2 }),
      isGone: ({ p, h }) => p.y > h + PIXEL * 3,
      draw: ({ ctx, p }) => square({ ctx, x: p.x + Math.sin(p.phase) * p.sway, y: p.y, size: p.size, color: '#ffffff', alpha: p.alpha }),
    },
    RAIN,
    {
      ...RAIN,
      id: 'storm',
      label: '雷雨',
      icon: '⚡',
      // 整張畫布閃一下：state 記下一次閃電還要等多久、這次閃了多久
      decorate: ({ ctx, w, h, dt, state = { wait: between(LIGHTNING_GAP), elapsed: null } }) => {
        const elapsed = state.elapsed == null ? null : state.elapsed + dt;
        const wait = state.wait - dt;
        const next = elapsed != null && elapsed > LIGHTNING_SEC ? { wait: between(LIGHTNING_GAP), elapsed: null } : wait <= 0 && elapsed == null ? { wait: 0, elapsed: 0 } : { wait, elapsed };
        if (next.elapsed != null && isLightningOn(next.elapsed) && !prefersReducedMotion()) {
          ctx.globalAlpha = LIGHTNING_ALPHA;
          ctx.fillStyle = '#e6eeff';
          ctx.fillRect(0, 0, w, h);
        }
        return next;
      },
    },
    {
      id: 'fog',
      label: '霧',
      icon: '🌫',
      area: 45000,
      // 一大片一大片的霧從左往右慢慢飄（進場是從左邊）
      spawn: ({ w, h, atTop }) => {
        const width = between({ min: 160, max: 320 });
        return { x: atTop ? -width : between({ min: -width, max: w }), y: between({ min: -20, max: h }), width, height: between({ min: 30, max: 70 }), vx: between({ min: 5, max: 12 }), alpha: between({ min: 0.04, max: 0.08 }) };
      },
      step: ({ p, dt }) => ({ ...p, x: p.x + p.vx * dt }),
      isGone: ({ p, w }) => p.x > w + 10,
      // 三層越來越小的方塊疊出柔和的邊
      draw: ({ ctx, p }) =>
        [0, 1, 2].forEach((layer) => {
          const inset = layer * 14;
          ctx.globalAlpha = p.alpha;
          ctx.fillStyle = '#dde3ec';
          ctx.fillRect(Math.round(p.x + inset), Math.round(p.y + inset / 2), Math.max(0, p.width - inset * 2), Math.max(0, p.height - inset));
        }),
    },
    {
      id: 'clouds',
      label: '雲',
      icon: '☁',
      area: 70000,
      // 像素雲在上半部從左往右飄（進場是從左邊）
      spawn: ({ w, h, atTop }) => {
        const scale = pick([3, 4, 5]);
        const width = CLOUD_SHAPE[0].length * PIXEL * scale;
        return { x: atTop ? -width : between({ min: -width, max: w }), y: between({ min: 0, max: h * 0.4 }), scale, width, vx: between({ min: 6, max: 16 }), alpha: between({ min: 0.1, max: 0.2 }) };
      },
      step: ({ p, dt }) => ({ ...p, x: p.x + p.vx * dt }),
      isGone: ({ p, w }) => p.x > w + 10,
      draw: ({ ctx, p }) =>
        CLOUD_SHAPE.forEach((row, rowIndex) =>
          [...row].forEach((cell, column) => {
            if (cell !== 'X') return;
            const size = PIXEL * p.scale;
            ctx.globalAlpha = p.alpha;
            ctx.fillStyle = '#e4e9f2';
            ctx.fillRect(Math.round(p.x + column * size), Math.round(p.y + rowIndex * size), size, size);
          }),
        ),
    },
    {
      id: 'sakura',
      label: '櫻花飄落',
      icon: '✿',
      area: 16000,
      spawn: ({ w, h, atTop }) => ({
        x: between({ min: -w * 0.2, max: w }),
        y: atTop ? -PIXEL * 3 : between({ min: 0, max: h }),
        vx: between({ min: 12, max: 32 }),
        vy: between({ min: 22, max: 48 }),
        sway: between({ min: 6, max: 16 }),
        phase: between({ min: 0, max: Math.PI * 2 }),
        color: pick(['#ffb7c5', '#ffc9d4', '#ff9fb8']),
        alpha: between({ min: 0.55, max: 0.85 }),
      }),
      step: ({ p, dt }) => ({ ...p, x: p.x + p.vx * dt, y: p.y + p.vy * dt, phase: p.phase + dt * 2 }),
      isGone: ({ p, w, h }) => p.y > h + PIXEL * 3 || p.x > w + PIXEL * 3,
      // 花瓣翻面：寬扁、細長輪流，看起來在轉
      draw: ({ ctx, p }) => {
        const x = p.x + Math.sin(p.phase) * p.sway;
        const isFlat = Math.sin(p.phase * 1.7) > 0;
        square({ ctx, x, y: p.y, size: PIXEL, color: p.color, alpha: p.alpha });
        square({ ctx, x: isFlat ? x + PIXEL : x, y: isFlat ? p.y : p.y + PIXEL, size: PIXEL, color: p.color, alpha: p.alpha });
      },
    },
    {
      id: 'leaves',
      label: '落葉',
      icon: '🍁',
      area: 20000,
      spawn: ({ w, h, atTop }) => ({
        x: between({ min: -w * 0.1, max: w }),
        y: atTop ? -PIXEL * 4 : between({ min: 0, max: h }),
        vx: between({ min: 10, max: 30 }),
        vy: between({ min: 30, max: 60 }),
        sway: between({ min: 10, max: 26 }),
        phase: between({ min: 0, max: Math.PI * 2 }),
        color: pick(['#e0782a', '#c9502a', '#e8a33a', '#a8452a']),
        alpha: between({ min: 0.6, max: 0.85 }),
      }),
      step: ({ p, dt }) => ({ ...p, x: p.x + p.vx * dt, y: p.y + p.vy * dt, phase: p.phase + dt * 1.6 }),
      isGone: ({ p, w, h }) => p.y > h + PIXEL * 4 || p.x > w + PIXEL * 4,
      // 葉子是斜的三格，左右擺動時翻向另一邊
      draw: ({ ctx, p }) => {
        const x = p.x + Math.sin(p.phase) * p.sway;
        const tilt = Math.cos(p.phase) > 0 ? 1 : -1;
        [0, 1, 2].forEach((i) => square({ ctx, x: x + (i - 1) * PIXEL * tilt, y: p.y + (i - 1) * PIXEL, size: PIXEL, color: p.color, alpha: p.alpha }));
      },
    },
    {
      id: 'bubbles',
      label: '泡泡',
      icon: '○',
      area: 22000,
      spawn: ({ w, h, atTop }) => ({
        x: between({ min: 0, max: w }),
        // 泡泡往上飄，所以「進場」是從下面
        y: atTop ? h + PIXEL * 4 : between({ min: 0, max: h }),
        vy: between({ min: 18, max: 40 }),
        sway: between({ min: 4, max: 12 }),
        phase: between({ min: 0, max: Math.PI * 2 }),
        radius: pick([1, 2, 2, 3]),
        alpha: between({ min: 0.35, max: 0.6 }),
      }),
      step: ({ p, dt }) => ({ ...p, y: p.y - p.vy * dt, phase: p.phase + dt * 1.4 }),
      isGone: ({ p }) => p.y < -PIXEL * 8,
      // 空心方圈＋左上一格亮點
      draw: ({ ctx, p }) => {
        const x = p.x + Math.sin(p.phase) * p.sway;
        const r = p.radius;
        Array.from({ length: r * 2 + 1 }, (_, i) => i - r).forEach((d) => {
          [[d, -r], [d, r], [-r, d], [r, d]].forEach(([dx, dy]) =>
            square({ ctx, x: x + dx * PIXEL, y: p.y + dy * PIXEL, size: PIXEL, color: '#bfe9ff', alpha: p.alpha }),
          );
        });
        if (r > 1) square({ ctx, x: x - (r - 1) * PIXEL, y: p.y - (r - 1) * PIXEL, size: PIXEL, color: '#ffffff', alpha: p.alpha + 0.3 });
      },
    },
    {
      id: 'fireflies',
      label: '螢火蟲',
      icon: '✦',
      area: 26000,
      spawn: ({ w, h }) => ({
        x: between({ min: 0, max: w }),
        y: between({ min: h * 0.2, max: h }),
        angle: between({ min: 0, max: Math.PI * 2 }),
        speed: between({ min: 8, max: 20 }),
        blink: between({ min: 0, max: Math.PI * 2 }),
        blinkSpeed: between({ min: 1.2, max: 2.4 }),
      }),
      step: ({ p, dt, w, h }) => ({
        ...p,
        // 方向慢慢亂轉；超出邊界從另一邊回來
        angle: p.angle + between({ min: -1.5, max: 1.5 }) * dt,
        x: (p.x + Math.cos(p.angle) * p.speed * dt + w) % w,
        y: (p.y + Math.sin(p.angle) * p.speed * dt + h) % h,
        blink: p.blink + p.blinkSpeed * dt,
      }),
      isGone: () => false,
      draw: ({ ctx, p }) => {
        const glow = Math.max(0, Math.sin(p.blink));
        if (glow < 0.05) return;
        square({ ctx, x: p.x - PIXEL, y: p.y - PIXEL, size: PIXEL * 3, color: '#d8f27a', alpha: glow * 0.18 });
        square({ ctx, x: p.x, y: p.y, size: PIXEL, color: '#eeffa8', alpha: glow * 0.9 });
      },
    },
    {
      id: 'meteor',
      label: '流星',
      icon: '☄',
      area: 12000,
      // 大部分是會閃的星星，少數是流星（過一陣子才劃過一次）
      spawn: ({ w, h }) =>
        Math.random() < 0.06
          ? { kind: 'meteor', x: between({ min: w * 0.3, max: w * 1.2 }), y: between({ min: -h * 0.2, max: h * 0.3 }), wait: between({ min: 1, max: 9 }), speed: between({ min: 420, max: 620 }), life: 0 }
          : { kind: 'star', x: between({ min: 0, max: w }), y: between({ min: 0, max: h }), blink: between({ min: 0, max: Math.PI * 2 }), blinkSpeed: between({ min: 0.6, max: 1.6 }) },
      step: ({ p, dt }) =>
        p.kind === 'star'
          ? { ...p, blink: p.blink + p.blinkSpeed * dt }
          : p.wait > 0
            ? { ...p, wait: p.wait - dt }
            : { ...p, x: p.x - p.speed * dt, y: p.y + p.speed * 0.45 * dt, life: p.life + dt },
      isGone: ({ p, h }) => p.kind === 'meteor' && (p.y > h + 40 || p.x < -80),
      draw: ({ ctx, p }) => {
        if (p.kind === 'star') {
          square({ ctx, x: p.x, y: p.y, size: PIXEL, color: '#e8ecff', alpha: 0.25 + 0.45 * Math.max(0, Math.sin(p.blink)) });
          return;
        }
        if (p.wait > 0) return;
        Array.from({ length: 9 }).forEach((_, i) =>
          square({ ctx, x: p.x + i * PIXEL * 2, y: p.y - i * PIXEL * 0.9, size: PIXEL, color: i === 0 ? '#ffffff' : '#bcd0ff', alpha: 0.85 * (1 - i / 9) }),
        );
      },
    },
  ];
  const effectOf = (id) => EFFECTS.find((effect) => effect.id === id) ?? null;

  // 畫布 → { effect, particles, size }；迴圈只看這張表
  const instances = new Map();
  const loop = { frame: null, last: 0 };

  // intensity：密度倍數（即時天氣的雨量、雪量）
  const targetCount = ({ effect, w, h, intensity = 1 }) => Math.min(MAX_PARTICLES, Math.round(((w * h) / effect.area) * intensity));

  // 粒子數跟著畫布大小與密度調整：少了補（從上方進場），多了砍掉
  const fitCount = ({ particles, effect, w, h, intensity }) => {
    const target = targetCount({ effect, w, h, intensity });
    if (particles.length > target) return particles.slice(0, target);
    return [...particles, ...Array.from({ length: target - particles.length }, () => effect.spawn({ w, h, atTop: true }))];
  };

  const resize = ({ canvas, w, h }) => {
    const dpr = window.devicePixelRatio || 1;
    const width = Math.round(w * dpr);
    const height = Math.round(h * dpr);
    if (canvas.width !== width) canvas.width = width;
    if (canvas.height !== height) canvas.height = height;
    return dpr;
  };

  const drawInstance = ({ canvas, instance, dt }) => {
    const rect = canvas.getBoundingClientRect();
    if (rect.width === 0 || rect.height === 0) return instance;
    const { width: w, height: h } = rect;
    const { effect, intensity } = instance;
    const dpr = resize({ canvas, w, h });
    const particles = fitCount({ particles: instance.particles, effect, w, h, intensity })
      .map((p) => effect.step({ p, dt, w, h }))
      .map((p) => (effect.isGone({ p, w, h }) ? effect.spawn({ w, h, atTop: true }) : p));
    const ctx = canvas.getContext('2d');
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    particles.forEach((p) => effect.draw({ ctx, p }));
    const state = effect.decorate ? effect.decorate({ ctx, w, h, dt, state: instance.state }) : undefined;
    ctx.globalAlpha = 1;
    return { ...instance, particles, state };
  };

  const tick = (now) => {
    const dt = Math.min(MAX_FRAME_SEC, (now - (loop.last || now)) / MS_PER_SEC);
    loop.last = now;
    [...instances.keys()].filter((canvas) => !canvas.isConnected).forEach((canvas) => instances.delete(canvas));
    // 省電模式：清掉畫面、整個迴圈停下來（不是每一格都醒來什麼都不做），關掉省電再由 ensureLoop 重新開始
    if (window.__paPowerSave?.isOn()) {
      [...instances.keys()].forEach((canvas) => canvas.getContext('2d')?.clearRect(0, 0, canvas.width, canvas.height));
      loop.frame = null;
      loop.last = 0;
      return;
    }
    if (!document.hidden) {
      [...instances.entries()].forEach(([canvas, instance]) => instances.set(canvas, drawInstance({ canvas, instance, dt })));
    }
    if (instances.size === 0) {
      loop.frame = null;
      loop.last = 0;
      return;
    }
    loop.frame = requestAnimationFrame(tick);
  };

  const ensureLoop = () => {
    if (loop.frame === null && instances.size > 0 && !window.__paPowerSave?.isOn()) loop.frame = requestAnimationFrame(tick);
  };
  // 省電模式開關：開了由 tick 自己停，關了重新開始
  window.__paPowerSave?.onChange(() => ensureLoop());

  // host 裡放（或拿掉）天氣畫布；同一種效果重複呼叫不會重設粒子（只換密度）
  const attach = ({ host, effectId, intensity = 1 }) => {
    const existing = host.querySelector(`:scope > .${CANVAS_CLASS}`);
    const effect = effectOf(effectId);
    if (!effect) {
      if (existing) {
        instances.delete(existing);
        existing.remove();
      }
      return;
    }
    const canvas =
      existing ??
      (() => {
        const created = document.createElement('canvas');
        created.className = CANVAS_CLASS;
        host.append(created);
        return created;
      })();
    const current = instances.get(canvas);
    if (current?.effect === effect) {
      if (current.intensity !== intensity) instances.set(canvas, { ...current, intensity });
      return;
    }
    const rect = canvas.getBoundingClientRect();
    const w = rect.width || window.innerWidth;
    const h = rect.height || window.innerHeight;
    // 一開始就鋪滿整個畫面，不要等粒子從上面慢慢落下來
    instances.set(canvas, { effect, intensity, particles: Array.from({ length: targetCount({ effect, w, h, intensity }) }, () => effect.spawn({ w, h, atTop: false })) });
    ensureLoop();
  };

  const style = () => {
    const el = document.createElement('style');
    el.textContent = `.${CANVAS_CLASS} { position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; }`;
    document.head.append(el);
  };

  window.__pixelAgentsApp.weather = {
    EFFECTS: EFFECTS.map(({ id, label, icon }) => ({ id, label, icon })),
    labelOf: (id) => effectOf(id)?.label ?? null,
    attach,
  };

  if (document.head) style();
  else document.addEventListener('DOMContentLoaded', style, { once: true });
})();
