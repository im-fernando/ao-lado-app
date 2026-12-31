import { expect, it } from 'vitest';

import { when } from '../src/painel';

const seconds = (date: Date) => BigInt(Math.floor(date.getTime() / 1000));

it('hoje mostra só a hora; antes, o dia também', () => {
  const now = new Date(2026, 11, 30, 18, 0);
  expect(when(seconds(new Date(2026, 11, 30, 17, 42)), now)).toBe('hoje, 17:42');
  expect(when(seconds(new Date(2026, 11, 29, 17, 42)), now)).toBe('29/12/2026 17:42');
});

it('sem data não inventa 1970', () => {
  expect(when(0n)).toBe('');
});
