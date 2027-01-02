// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { control } from '../src/entrada';
import { Session } from '../src/sessao';
import { position, SHORTCUTS } from '../src/teclas';

let canvas: HTMLCanvasElement;
let sent: string[];
let stop: () => void;
let rightIsMeta = false;
const NAMES = new Map(
  ['MetaLeft', 'ControlLeft', 'ControlRight', 'KeyR', 'KeyV', 'AltLeft', 'Tab'].map((code) => [
    position(code, 'Windows'),
    code,
  ]),
);

beforeEach(() => {
  vi.useFakeTimers();
  canvas = document.createElement('canvas');
  document.body.append(canvas);
  sent = [];
  const session = {
    platform: 'Windows',
    key: (code: number, down: boolean) => sent.push(`${down ? '+' : '-'}${NAMES.get(code)}`),
    copy: () => sent.push('texto'),
  };
  stop = control(
    session as unknown as Session,
    canvas,
    () => true,
    () => false,
    () => rightIsMeta,
  );
});
afterEach(() => {
  stop();
  canvas.remove();
  rightIsMeta = false;
  vi.useRealTimers();
});
const key = (type: 'keydown' | 'keyup', code: string, more: KeyboardEventInit = {}) =>
  canvas.dispatchEvent(
    new KeyboardEvent(type, { code, cancelable: true, bubbles: true, ...more }),
  );

it('o GNOME fica com a Super: ela vai junto com a letra que chegou', () => {
  key('keydown', 'KeyR', { metaKey: true });
  key('keyup', 'MetaLeft');
  key('keyup', 'KeyR');
  expect(sent).toEqual(['+MetaLeft', '+KeyR', '-MetaLeft', '-KeyR']);
});

it('Super que ninguém avisou que soltou não fica presa lá', () => {
  key('keydown', 'KeyR', { metaKey: true });
  key('keyup', 'KeyR', { metaKey: true });
  key('keydown', 'KeyV');
  expect(sent).toEqual(['+MetaLeft', '+KeyR', '-KeyR', '-MetaLeft', '+KeyV']);
});

it('onde a Windows chega, nada é repetido', () => {
  key('keydown', 'MetaLeft', { metaKey: true });
  key('keydown', 'KeyR', { metaKey: true });
  key('keyup', 'KeyR', { metaKey: true });
  key('keyup', 'MetaLeft');
  expect(sent).toEqual(['+MetaLeft', '+KeyR', '-KeyR', '-MetaLeft']);
});

it('Ctrl da direita como Windows: sozinho, com letra, e sem virar colar', () => {
  rightIsMeta = true;
  key('keydown', 'ControlRight', { ctrlKey: true });
  key('keydown', 'KeyV', { ctrlKey: true });
  vi.advanceTimersByTime(500);
  key('keyup', 'KeyV', { ctrlKey: true });
  key('keyup', 'ControlRight');
  expect(sent).toEqual(['+MetaLeft', '+KeyV', '-KeyV', '-MetaLeft']);
});

it('o botão aperta na ordem e solta de trás para a frente', () => {
  const session = Object.create(Session.prototype) as Session;
  Object.assign(session, {
    platform: 'Windows',
    key: (code: number, down: boolean) => sent.push(`${down ? '+' : '-'}${NAMES.get(code)}`),
  });
  session.chord(['AltLeft', 'Tab'], []);
  expect(sent).toEqual(['+AltLeft', '+Tab', '-Tab', '-AltLeft']);
  for (const [, codes] of SHORTCUTS) {
    for (const platform of ['Windows', 'Linux']) {
      expect(codes.every((code) => position(code, platform) !== undefined)).toBe(true);
    }
  }
});
