// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { control } from '../src/entrada';
import { KeyboardMode, type KeyEvent } from '../src/gerado/message_pb';
import { Session } from '../src/sessao';

let canvas: HTMLCanvasElement;
let field: HTMLTextAreaElement;
let sent: string[];
let stop: () => void;
let byLetter: boolean;

beforeEach(() => {
  vi.useFakeTimers();
  canvas = document.createElement('canvas');
  canvas.tabIndex = 0;
  document.body.append(canvas);
  sent = [];
  byLetter = true;
  const session = {
    platform: 'Windows',
    display: { x: 0, y: 0, width: 100, height: 100 },
    key: (code: number, down: boolean) => sent.push(`${down ? '+' : '-'}${code.toString(16)}`),
    write: (text: string) => sent.push(text),
    copy: (text: string) => sent.push(`copia:${text}`),
    mouse: () => sent.push('mouse'),
  };
  stop = control(session as unknown as Session, canvas, () => true, () => byLetter);
  canvas.focus();
  field = document.querySelector('#typing')!;
});
afterEach(() => {
  stop();
  canvas.remove();
  vi.useRealTimers();
});

const fire = (type: string, code: string, key: string, more: KeyboardEventInit = {}) => {
  const event = new KeyboardEvent(type, { code, key, cancelable: true, bubbles: true, ...more });
  document.activeElement!.dispatchEvent(event);
  return event;
};
const down = (code: string, key: string, more?: KeyboardEventInit) => fire('keydown', code, key, more);
const up = (code: string, key: string, more?: KeyboardEventInit) => fire('keyup', code, key, more);
const input = (data: string, inputType = 'insertText') =>
  field.dispatchEvent(new InputEvent('input', { data, inputType, bubbles: true }));

it('o teclado fica no campo que junta os acentos, e só neste modo', () => {
  expect(document.activeElement).toBe(field);
  byLetter = false;
  canvas.focus();
  expect(document.activeElement).toBe(canvas);
  down('Semicolon', 'ç');
  up('Semicolon', 'ç');
  expect(sent).toEqual(['+27', '-27']);
});

it('letra, número, símbolo e ç vão como saem aqui, e segurar repete', () => {
  for (const [code, key] of [['Semicolon', 'ç'], ['Digit7', '7'], ['IntlRo', '/'], ['KeyA', 'a']] as const) {
    expect(down(code, key).defaultPrevented).toBe(true);
    up(code, key);
  }
  down('KeyA', 'a');
  down('KeyA', 'a', { repeat: true });
  expect(sent).toEqual(['ç', '7', '/', 'a', 'a', 'a']);
});

it('o acento espera a letra', () => {
  expect(down('BracketLeft', 'Dead').defaultPrevented).toBe(false);
  up('BracketLeft', 'Dead');
  expect(down('KeyA', 'a').defaultPrevented).toBe(false);
  input('á');
  up('KeyA', 'a');
  down('KeyB', 'b');
  expect(sent).toEqual(['á', 'b']);
});

it('o acento que o navegador compõe só vai pronto', () => {
  down('BracketLeft', 'Dead');
  field.dispatchEvent(new CompositionEvent('compositionstart'));
  field.dispatchEvent(new InputEvent('input', { data: '´', inputType: 'insertCompositionText', isComposing: true }));
  down('KeyE', 'é', { isComposing: true });
  field.dispatchEvent(new CompositionEvent('compositionend', { data: 'é' }));
  input('é', 'insertCompositionText');
  expect(sent).toEqual(['é']);
});

it('acento sozinho sai com o espaço, e o Backspace desiste dele', () => {
  down('Quote', 'Dead');
  expect(down('Space', ' ').defaultPrevented).toBe(false);
  input('~');
  down('Quote', 'Dead');
  down('Backspace', 'Backspace');
  up('Backspace', 'Backspace');
  down('KeyA', 'a');
  expect(sent).toEqual(['~', 'a']);
});

it('o AltGr do Windows escolhe a letra e não vira atalho', () => {
  const graph = { ctrlKey: true, altKey: true, modifierAltGraph: true };
  down('ControlLeft', 'Control', { ctrlKey: true });
  down('AltRight', 'AltGraph', graph);
  down('ControlLeft', 'Control', { ...graph, repeat: true });
  down('KeyQ', '/', graph);
  up('KeyQ', '/', graph);
  down('Enter', 'Enter', graph);
  up('Enter', 'Enter', graph);
  up('ControlLeft', 'Control');
  up('AltRight', 'AltGraph');
  expect(sent).toEqual(['+1d', '-1d', '/', '+1c', '-1c']);
});

it('Ctrl+Alt que faz uma letra solta os dois lá antes dela', () => {
  down('ControlLeft', 'Control', { ctrlKey: true });
  down('AltLeft', 'Alt', { ctrlKey: true, altKey: true });
  down('KeyQ', '/', { ctrlKey: true, altKey: true, modifierAltGraph: true });
  up('AltLeft', 'Alt');
  up('ControlLeft', 'Control');
  expect(sent).toEqual(['+1d', '+38', '-38', '-1d', '/']);
});

it('atalho vai como tecla', () => {
  down('ControlLeft', 'Control', { ctrlKey: true });
  down('KeyC', 'c', { ctrlKey: true });
  up('KeyC', 'c', { ctrlKey: true });
  down('ShiftLeft', 'Shift', { ctrlKey: true, shiftKey: true });
  down('Escape', 'Escape', { ctrlKey: true, shiftKey: true });
  up('Escape', 'Escape');
  up('ShiftLeft', 'Shift');
  up('ControlLeft', 'Control');
  expect(sent).toEqual(['+1d', '+2e', '-2e', '+2a', '+1', '-1', '-2a', '-1d']);
  sent.length = 0;
  down('AltLeft', 'Alt', { altKey: true });
  down('F4', 'F4', { altKey: true });
  up('F4', 'F4');
  up('AltLeft', 'Alt');
  down('MetaLeft', 'Meta', { metaKey: true });
  down('KeyR', 'r', { metaKey: true });
  up('KeyR', 'r');
  up('MetaLeft', 'Meta');
  expect(sent).toEqual(['+38', '+3e', '-3e', '-38', '+e05b', '+13', '-13', '-e05b']);
});

it('setas, espaço e teclado numérico continuam teclas', () => {
  for (const [code, key] of [['ArrowLeft', 'ArrowLeft'], ['Space', ' '], ['Numpad7', '7'], ['F1', 'F1']] as const) {
    down(code, key);
    up(code, key);
  }
  expect(sent).toEqual(['+e04b', '-e04b', '+39', '-39', '+47', '-47', '+3b', '-3b']);
});

it('o Shift sai para a letra e volta para a seta e para o clique', () => {
  down('ShiftLeft', 'Shift', { shiftKey: true });
  down('KeyA', 'A', { shiftKey: true });
  down('KeyB', 'B', { shiftKey: true });
  down('ArrowLeft', 'ArrowLeft', { shiftKey: true });
  up('ArrowLeft', 'ArrowLeft');
  down('KeyC', 'C', { shiftKey: true });
  canvas.dispatchEvent(new MouseEvent('mousedown', { button: 0 }));
  up('ShiftLeft', 'Shift');
  expect(sent).toEqual(['+2a', '-2a', 'A', 'B', '+2a', '+e04b', '-e04b', '-2a', 'C', '+2a', 'mouse', '-2a']);
});

it('sair do campo não deixa nada preso', () => {
  down('AltLeft', 'Alt', { altKey: true });
  down('BracketLeft', 'Dead');
  field.blur();
  expect(sent).toEqual(['+38', '-38']);
  canvas.focus();
  expect(down('KeyA', 'a').defaultPrevented).toBe(true);
  expect(sent).toEqual(['+38', '-38', 'a']);
});

it('colar mantém a ordem com o que se digita em seguida', () => {
  down('ControlLeft', 'Control', { ctrlKey: true });
  expect(down('KeyV', 'v', { ctrlKey: true }).defaultPrevented).toBe(false);
  const paste = new Event('paste', { bubbles: true, cancelable: true });
  Object.assign(paste, { clipboardData: { getData: () => 'olá' } });
  field.dispatchEvent(paste);
  expect(paste.defaultPrevented).toBe(true);
  up('KeyV', 'v', { ctrlKey: true });
  up('ControlLeft', 'Control');
  down('Semicolon', 'ç');
  expect(sent).toEqual(['+1d', 'copia:olá']);
  vi.runAllTimers();
  expect(sent).toEqual(['+1d', 'copia:olá', '+2f', '-2f', '-1d', 'ç']);
});

it('a mensagem da letra, e nada quando é só para ver', () => {
  const messages: KeyEvent[] = [];
  const session = Object.create(Session.prototype) as Session;
  Object.assign(session, {
    controls: true,
    viewOnly: false,
    platform: 'Windows',
    link: { send: ({ value }: { value: KeyEvent }) => messages.push(value) },
  });
  session.write('ç', [3]);
  session.write('😀', []);
  session.platform = 'Linux';
  session.write('Ç', [3]);
  session.viewOnly = true;
  session.write('x', []);
  expect(messages).toEqual([
    { down: true, mode: KeyboardMode.Translate, union: { case: 'seq', value: 'ç' }, modifiers: [3] },
    { down: true, mode: KeyboardMode.Legacy, union: { case: 'seq', value: '😀' }, modifiers: [] },
    { down: true, mode: KeyboardMode.Translate, union: { case: 'seq', value: 'Ç' }, modifiers: [] },
  ]);
});
