import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { Waiting } from '../src/espera';
import { isAway } from '../src/motivo';

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal('window', globalThis);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function make() {
  const seen = { tries: 0, seconds: -1, gaveUp: 0 };
  const waiting: Waiting = new Waiting({
    onTry: () => {
      seen.tries += 1;
      waiting.missed();
    },
    onTick: (s) => {
      seen.seconds = s;
    },
    onGiveUp: () => {
      seen.gaveUp += 1;
    },
  });
  return { waiting, seen };
}

it('tenta a cada 10 segundos, conta o tempo e desiste em 15 minutos', () => {
  const { waiting, seen } = make();
  waiting.missed();
  expect(seen).toEqual({ tries: 0, seconds: 0, gaveUp: 0 });
  vi.advanceTimersByTime(42_000);
  expect(seen).toMatchObject({ tries: 4, seconds: 42 });
  vi.advanceTimersByTime(60 * 60_000);
  expect(seen).toMatchObject({ tries: 90, gaveUp: 1 });
  expect(waiting.on).toBe(false);
});

it('entrou ou desistiu, para de tentar', () => {
  const { waiting, seen } = make();
  waiting.missed();
  waiting.tryNow();
  waiting.stop();
  vi.advanceTimersByTime(60_000);
  expect(seen.tries).toBe(1);
});

it('só espera quando o computador sumiu, e não quando recusou', () => {
  expect(isAway('O computador está desligado ou sem internet.')).toBe(true);
  expect(isAway('O passe venceu.')).toBe(false);
  expect(isAway('Closed manually by the peer')).toBe(false);
});
