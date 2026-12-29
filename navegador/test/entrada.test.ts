// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { control } from '../src/entrada';
import type { Session } from '../src/sessao';

let canvas: HTMLCanvasElement;
let sent: string[];
let stop: () => void;

beforeEach(() => {
  vi.useFakeTimers();
  canvas = document.createElement('canvas');
  document.body.append(canvas);
  sent = [];
  const session = {
    platform: 'Linux',
    display: { x: 0, y: 0, width: 100, height: 100 },
    key: (code: number, down: boolean) => sent.push(`${down ? '+' : '-'}${code}`),
    copy: (text: string) => sent.push(`texto:${text}`),
    mouse: (mask: number) => sent.push(`mouse:${mask}`),
  };
  stop = control(session as unknown as Session, canvas);
});
afterEach(() => {
  stop();
  canvas.remove();
  vi.useRealTimers();
});

const key = (type: string, code: string, ctrlKey = false) => {
  const event = new KeyboardEvent(type, { code, ctrlKey, cancelable: true, bubbles: true });
  canvas.dispatchEvent(event);
  return event;
};
const paste = (text: string) => {
  const event = new Event('paste', { bubbles: true, cancelable: true });
  Object.assign(event, { clipboardData: { getData: () => text } });
  document.dispatchEvent(event);
};

it('colar: o texto vai antes do Ctrl+V, e as teclas mantêm a ordem', () => {
  key('keydown', 'ControlLeft', true);
  expect(key('keydown', 'KeyV', true).defaultPrevented).toBe(false);
  paste('olá');
  key('keyup', 'KeyV', true);
  key('keyup', 'ControlLeft');
  expect(sent).toEqual(['+37', 'texto:olá']);
  vi.runAllTimers();
  expect(sent).toEqual(['+37', 'texto:olá', '+55', '-55', '-37']);
});

it('sem nada para colar, o Ctrl+V vai assim mesmo', () => {
  key('keydown', 'KeyV', true);
  vi.runAllTimers();
  expect(sent).toEqual(['+55']);
});

it('sair da janela solta o que ficou apertado', () => {
  key('keydown', 'AltLeft');
  canvas.dispatchEvent(new Event('blur'));
  expect(sent).toEqual(['+64', '-64']);
});

it('tecla que não existe lá continua sendo do navegador', () => {
  expect(key('keydown', 'BrowserBack').defaultPrevented).toBe(false);
  expect(sent).toEqual([]);
});
