// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { Call } from '../src/voz';

let did: string[];
let at = 0n;
const line = {
  ask: (when: bigint) => {
    at = when;
    did.push('chama');
  },
  start: () => did.push('formato'),
  send: () => did.push('som'),
  hangUp: () => did.push('desliga'),
  listen: (on: boolean) => did.push(on ? 'ouve' : 'para de ouvir'),
};
const mic = {
  start: (send: (data: Uint8Array) => void) => send(new Uint8Array()),
  close: () => did.push('fecha o microfone'),
  onLost: (tell: () => void) => {
    lose = tell;
  },
  muted: false,
};
let lose: () => void;
const make = (ask: () => Promise<typeof mic> = async () => mic) =>
  new Call({ onChange: () => undefined, onProblem: (text) => did.push(text) }, ask);

beforeEach(() => {
  vi.useFakeTimers();
  did = [];
});
afterEach(() => vi.useRealTimers());

it('chama, atendem, fala e desliga', async () => {
  const call = make();
  await call.start(line);
  expect(call.state).toBe('ringing');
  // Resposta de outra chamada não abre o microfone.
  call.answered(true, at - 1n);
  expect(call.state).toBe('ringing');
  call.answered(true, at);
  expect(did).toEqual(['chama', 'ouve', 'formato', 'som']);
  call.muted = true;
  expect(mic.muted).toBe(true);
  did = [];
  call.hangUp();
  expect(did).toEqual(['desliga', 'para de ouvir', 'fecha o microfone']);
  expect([call.state, call.muted]).toEqual(['idle', false]);
});

it('recusaram, ou ninguém atendeu: fecha o microfone e diz', async () => {
  const call = make();
  await call.start(line);
  call.answered(false, at);
  expect(did).toEqual(['chama', 'fecha o microfone', 'Recusaram a chamada.']);
  did = [];
  await call.start(line);
  vi.advanceTimersByTime(45_000);
  expect(did).toEqual(['chama', 'desliga', 'fecha o microfone', 'Ninguém atendeu a chamada.']);
});

it('sem microfone, nem chama', async () => {
  const call = make(async () => {
    throw new DOMException('', 'NotAllowedError');
  });
  await call.start(line);
  expect(did).toEqual([expect.stringContaining('não deixou usar o microfone')]);
  expect(call.state).toBe('idle');
});

it('o acesso caiu com a pergunta do microfone aberta: ele não fica ligado', async () => {
  let allow: (m: typeof mic) => void = () => undefined;
  const call = make(() => new Promise((resolve) => (allow = resolve)));
  const starting = call.start(line);
  call.lost();
  allow(mic);
  await starting;
  expect(did).toEqual(['fecha o microfone']);
  expect(call.state).toBe('idle');
});

it('desligam de lá, ou somem com o microfone', async () => {
  const call = make();
  await call.start(line);
  call.answered(true, at);
  did = [];
  call.closedThere();
  expect(did).toEqual(['Desligaram a chamada.', 'para de ouvir', 'fecha o microfone']);
  await call.start(line);
  call.answered(true, at);
  did = [];
  lose();
  expect(did[0]).toBe('desliga');
  expect(call.state).toBe('idle');
});
