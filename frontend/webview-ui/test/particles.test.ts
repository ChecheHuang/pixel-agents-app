import { describe, expect, it } from 'vitest';

import { PARTICLE_EFFECTS } from '../src/office/sprites/typingParticleSprites.js';
import { MAX_PARTICLES, spawnParticle, stepParticles } from '../src/typing/particles.js';

const effect = PARTICLE_EFFECTS.hearts;
const spawn = (items: ReturnType<typeof spawnParticle>) =>
  spawnParticle({ effect, items, cols: 100, rows: 20, random: () => 0 });

describe('particles', () => {
  it('打再快也不超過上限', () => {
    const items = Array.from({ length: MAX_PARTICLES + 5 }).reduce<ReturnType<typeof spawn>>(
      (all) => spawn(all),
      [],
    );
    expect(items).toHaveLength(MAX_PARTICLES);
  });

  it('活滿壽命就消失', () => {
    const last = Array.from({ length: effect.life }).reduce<ReturnType<typeof spawn>>(
      (items) => stepParticles({ effect, items, rows: 20 }),
      spawn([]),
    );
    expect(last).toHaveLength(0);
  });
});
