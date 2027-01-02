// @vitest-environment jsdom
import { beforeEach, expect, it, vi } from 'vitest';

import type { DisplayInfo, Message } from '../src/gerado/message_pb';
import { toRemote } from '../src/mouse';
import { monitorMap } from '../src/paineis';
import { Session } from '../src/sessao';
import { around } from '../src/video';

const link = vi.hoisted(() => ({
  sent: [] as { case: string; value: { union?: { case: string; value: unknown } } }[],
  hear: (_: unknown): void => undefined,
}));
vi.mock('../src/conexao', () => ({
  VERSION: '1',
  connect: async () => ({
    send: (message: (typeof link.sent)[number]) => link.sent.push(message),
    listen: (hear: (message: unknown) => void) => {
      link.hear = hear;
    },
    close: () => undefined,
  }),
}));

// O principal à direita, e o outro à esquerda dele, menor e mais baixo.
const main = { x: 0, y: 0, width: 1920, height: 1080 };
const left = { x: -1280, y: 200, width: 1280, height: 720 };
const displays = [main, left] as DisplayInfo[];
const misc = () =>
  link.sent.flatMap(({ value }) => (value.union ? [[value.union.case, value.union.value]] : []));
let session: Session;
const canvas = document.createElement('canvas');

beforeEach(async () => {
  link.sent = [];
  const none = () => undefined;
  session = new Session(canvas, {
    onStep: none,
    onReady: none,
    onDisplays: none,
    onControl: none,
    onPrivacy: none,
    onCursor: none,
    onCopied: none,
    onChat: none,
    onAnswer: none,
    onHangUp: none,
    onSound: none,
    onEnd: none,
  });
  await session.open({} as never, { engineId: '1', ticket: '', person: '' });
  const peerInfo = { platform: 'Windows', platformAdditions: '', displays, currentDisplay: 0 };
  link.hear({
    union: { case: 'loginResponse', value: { union: { case: 'peerInfo', value: peerInfo } } },
  } as unknown as Message);
  link.sent = [];
});

it('todos juntos: a imagem é a volta de todos, e o clique cai no monitor certo', () => {
  session.watchAll();
  expect(session.display).toEqual({ x: -1280, y: 0, width: 3200, height: 1080 });
  expect([canvas.width, canvas.height]).toEqual([3200, 1080]);
  expect(misc()).toEqual([
    ['captureDisplays', expect.objectContaining({ set: [0, 1] })],
    ['refreshVideo', true],
  ]);
  const box = { left: 0, top: 0, width: 1600, height: 540 };
  expect(toRemote(0, 150, box, around(displays))).toEqual({ x: -1280, y: 300 });
  expect(toRemote(640, 0, box, around(displays))).toEqual({ x: 0, y: 0 });
});

it('volta para um só pedindo a imagem inteira, porque ela já vinha', () => {
  session.watchAll();
  link.sent = [];
  session.watch(1);
  expect(session.display).toMatchObject(left);
  expect(misc().map(([kind]) => kind)).toEqual(['switchDisplay', 'captureDisplays', 'refreshVideo']);
  link.sent = [];
  session.watch(0);
  expect(misc().map(([kind]) => kind)).toEqual(['switchDisplay', 'captureDisplays']);
});

it('desligaram um monitor: junta os que ficaram, ou mostra o único', () => {
  session.watchAll();
  link.hear({ union: { case: 'peerInfo', value: { displays: [main] } } });
  expect(session.together).toBe(false);
  expect(session.display).toMatchObject(main);
});

it('no mapa, todos juntos acende todos', () => {
  const pressed = (current?: number) =>
    [...monitorMap(displays, current, () => undefined).querySelectorAll('button')].map(
      (b) => b.ariaPressed,
    );
  expect(pressed()).toEqual(['true', 'true']);
  expect(pressed(1)).toEqual(['false', 'true']);
});

it('muda a resolução do monitor que se vê, e lembra a de cada um', () => {
  expect(session.monitor?.available).toEqual([]);
  const resolutions = { resolutions: [{ width: 1366, height: 768 }] };
  const originalResolution = { width: 1280, height: 720 };
  link.hear({
    union: {
      case: 'misc',
      value: {
        union: {
          case: 'switchDisplay',
          value: { display: 1, ...left, resolutions, originalResolution },
        },
      },
    },
  });
  session.watch(1);
  expect(session.monitor).toMatchObject({
    now: left,
    original: originalResolution,
    available: resolutions.resolutions,
  });
  link.sent = [];
  session.resize({ width: 1366, height: 768 });
  expect(misc()).toEqual([
    [
      'changeDisplayResolution',
      expect.objectContaining({
        display: 1,
        resolution: expect.objectContaining({ width: 1366, height: 768 }) as unknown,
      }),
    ],
  ]);
  session.watchAll();
  expect(session.monitor).toBeUndefined();
});

it('só olhando, não reinicia nem muda a resolução', () => {
  session.viewOnly = true;
  session.restart();
  session.resize({ width: 1366, height: 768 });
  expect(misc()).toEqual([]);
  session.viewOnly = false;
  session.restart();
  expect(misc()).toEqual([['restartRemoteDevice', true]]);
});
