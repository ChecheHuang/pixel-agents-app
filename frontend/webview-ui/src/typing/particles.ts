/** 打字特效的小圖（花、愛心…）怎麼生、怎麼動。純計算，畫在 particleLoop.ts。 */

export interface ParticleEffect {
  sprites: ReadonlyArray<readonly string[]>;
  /** 每格往下移多少（負的往上）。 */
  vy: number;
  /** 活幾格。 */
  life: number;
  /** 左右晃的幅度。 */
  sway?: number;
  /** 從上面飄下來；沒設就從底邊冒出。 */
  fromTop?: boolean;
  /** 由下往上長出來。 */
  grows?: boolean;
  twinkle?: boolean;
  /** 最後幾格淡出。 */
  fadeSteps?: number;
}

export interface Particle {
  sprite: readonly string[];
  x: number;
  y: number;
  age: number;
  seed: number;
}

/** 同時最多幾個：打再快也不會越畫越多。 */
export const MAX_PARTICLES = 40;
const DEFAULT_FADE_STEPS = 8;

export function spawnParticle({
  effect,
  items,
  cols,
  rows,
  random,
}: {
  effect: ParticleEffect;
  items: readonly Particle[];
  cols: number;
  rows: number;
  random: () => number;
}): Particle[] {
  const sprite = effect.sprites[Math.floor(random() * effect.sprites.length)];
  const x = random() * Math.max(0, cols - sprite[0].length);
  const y = effect.fromTop ? -sprite.length : rows - sprite.length;
  return [...items, { sprite, x, y, age: 0, seed: random() * 6 }].slice(-MAX_PARTICLES);
}

export function stepParticles({
  effect,
  items,
  rows,
}: {
  effect: ParticleEffect;
  items: readonly Particle[];
  rows: number;
}): Particle[] {
  return items
    .map((item) => ({
      ...item,
      age: item.age + 1,
      y: Math.min(rows - item.sprite.length, item.y + effect.vy),
      x: item.x + (effect.sway ? Math.sin((item.age + item.seed * 10) / 6) * effect.sway : 0),
    }))
    .filter((item) => item.age < effect.life);
}

/** 這一格要畫多透明、露出下面幾列。 */
export function particleLook({ effect, item }: { effect: ParticleEffect; item: Particle }): {
  alpha: number;
  rows: number;
} {
  const isBlinking = effect.twinkle === true && item.age % 8 > 5;
  const fade = Math.min(1, (effect.life - item.age) / (effect.fadeSteps ?? DEFAULT_FADE_STEPS));
  return {
    alpha: isBlinking ? 0 : fade,
    rows: effect.grows
      ? Math.min(item.sprite.length, 1 + Math.floor(item.age / 2))
      : item.sprite.length,
  };
}
