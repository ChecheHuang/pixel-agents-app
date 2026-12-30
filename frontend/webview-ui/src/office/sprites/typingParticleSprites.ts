/** 打字特效（火焰以外）的像素圖與動法。 */
import type { ParticleEffect } from '../../typing/particles.js';

const COLORS: Readonly<Record<string, string>> = {
  O: '#2a2438',
  P: '#f48fa6',
  p: '#ffc2d1',
  W: '#fff6e8',
  Y: '#ffd866',
  G: '#98c379',
  g: '#6f9a58',
  B: '#a8d8ff',
  L: '#c9a6ff',
};

const flower = (petal: string) => [
  `.${petal}${petal}.${petal}${petal}.`,
  petal.repeat(7),
  `.${petal}${petal}Y${petal}${petal}.`,
  petal.repeat(7),
  `.${petal}${petal}.${petal}${petal}.`,
  '...g...',
  '.GGg...',
  '...gGG.',
  '...g...',
];

export type ParticleKind = 'flowers' | 'hearts' | 'paws' | 'stars' | 'snow';

export const PARTICLE_EFFECTS: Readonly<Record<ParticleKind, ParticleEffect>> = {
  flowers: { sprites: [flower('P'), flower('W'), flower('L')], vy: 0, life: 45, grows: true },
  hearts: {
    sprites: [
      ['.OO.OO.', 'OppOPPO', 'OpPPPPO', 'OPPPPPO', '.OPPPO.', '..OPO..', '...O...'],
      ['.P.P.', 'PpPPP', '.PPP.', '..P..'],
    ],
    vy: -0.28,
    life: 34,
    sway: 0.5,
  },
  paws: {
    sprites: [
      [
        '...PP.PP...',
        '.P.PP.PP.P.',
        'PP.......PP',
        'PP..PPP..PP',
        '...PPPPP...',
        '..PPPPPPP..',
        '..PPPPPPP..',
        '...PP.PP...',
      ],
    ],
    vy: -0.05,
    life: 40,
    fadeSteps: 25,
  },
  stars: {
    sprites: [
      ['...Y...', '...Y...', '..YWY..', 'YYWWWYY', '..YWY..', '...Y...', '...Y...'],
      ['.Y.', 'YWY', '.Y.'],
    ],
    vy: -0.12,
    life: 24,
    twinkle: true,
  },
  snow: {
    sprites: [
      ['B.W.B', '.WWW.', 'WWWWW', '.WWW.', 'B.W.B'],
      ['.W.', 'WWW', '.W.'],
    ],
    vy: 0.3,
    life: 80,
    fromTop: true,
    sway: 0.4,
  },
};

export const PARTICLE_COLORS = COLORS;
