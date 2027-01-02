import { expect, it } from 'vitest';

import { bestResolution, inWords } from '../src/resolucao';

const of = (...sizes: [number, number][]) => sizes.map(([width, height]) => ({ width, height }));

it('a maior que cabe inteira no monitor daqui', () => {
  const available = of([1024, 768], [1920, 1080], [1366, 768], [2560, 1440], [1080, 1920]);
  expect(bestResolution(available, { width: 1920, height: 1080 })).toEqual(of([1920, 1080])[0]);
  expect(bestResolution(available, { width: 1440, height: 900 })).toEqual(of([1366, 768])[0]);
  expect(bestResolution(available, { width: 800, height: 600 })).toBeUndefined();
  expect(bestResolution([], { width: 800, height: 600 })).toBeUndefined();
  expect(inWords({ width: 1366, height: 768 })).toBe('1366×768');
});
