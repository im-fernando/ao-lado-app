import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';

import { ClipboardFormat, ClipboardSchema } from '../src/gerado/message_pb';
import { reasonInPortuguese } from '../src/motivo';
import { buttonMask, toRemote } from '../src/mouse';
import { position } from '../src/teclas';
import { copiedText } from '../src/texto';

describe('mouse', () => {
  it('usa os números do motor', () => {
    expect(buttonMask(0, true)).toBe((1 << 3) | 1);
    expect(buttonMask(2, false)).toBe((2 << 3) | 2);
    expect(buttonMask(1, true)).toBe((4 << 3) | 1);
  });

  it('acerta o ponto no segundo monitor e não passa da borda', () => {
    const box = { left: 10, top: 20, width: 960, height: 540 };
    const display = { x: -1920, y: 100, width: 1920, height: 1080 };
    expect(toRemote(10, 20, box, display)).toEqual({ x: -1920, y: 100 });
    expect(toRemote(490, 290, box, display)).toEqual({ x: -960, y: 640 });
    expect(toRemote(5000, 5000, box, display)).toEqual({ x: -1, y: 1179 });
  });
});

describe('teclado', () => {
  it('manda a posição que cada sistema entende', () => {
    expect(position('KeyA', 'Windows')).toBe(0x1e);
    expect(position('KeyA', 'Linux')).toBe(38);
    expect(position('ArrowLeft', 'Windows')).toBe(0xe04b);
    expect(position('ArrowLeft', 'Linux')).toBe(113);
    // A tecla / ? do teclado brasileiro.
    expect(position('IntlRo', 'Windows')).toBe(0x73);
    expect(position('BrowserBack', 'Windows')).toBeUndefined();
  });

  it('nenhuma posição se repete', () => {
    const codes =
      'Escape Digit1 Equal Tab KeyQ Enter ControlLeft KeyA Backslash KeyZ ShiftRight AltLeft Space CapsLock F1 F10 NumLock Numpad7 NumpadAdd Numpad0 NumpadDecimal F11 F12 IntlRo NumpadEnter AltRight Home Delete MetaLeft'.split(
        ' ',
      );
    for (const system of ['Windows', 'Linux']) {
      const all = codes.map((c) => position(c, system));
      expect(all).not.toContain(undefined);
      expect(new Set(all).size).toBe(codes.length);
    }
  });
});

describe('texto copiado', () => {
  const clip = (format: ClipboardFormat, content: Uint8Array, compress = false) =>
    create(ClipboardSchema, { format, content, compress });

  it('pega o texto e ignora o resto', () => {
    const text = clip(ClipboardFormat.Text, new TextEncoder().encode('ação'));
    expect(copiedText([clip(ClipboardFormat.ImagePng, new Uint8Array(3)), text])).toBe('ação');
    expect(copiedText([clip(ClipboardFormat.ImagePng, new Uint8Array(3))])).toBeUndefined();
  });

  it('abre o comprimido', () => {
    // `printf 'olá olá olá olá olá olá olá' | zstd -c | base64`
    const zstd = Uint8Array.from(atob('KLUv/QRYXQAAKG9sw6EgAQC4ixYakDdu'), (c) => c.charCodeAt(0));
    expect(copiedText([clip(ClipboardFormat.Text, zstd, true)])).toBe(
      'olá olá olá olá olá olá olá',
    );
  });
});

it('motivo do motor vira português, e o nosso passa inteiro', () => {
  expect(reasonInPortuguese('Closed manually by the peer')).toMatch(/encerrou o acesso/);
  expect(reasonInPortuguese('O passe venceu.')).toBe('O passe venceu.');
  expect(reasonInPortuguese('')).toBe('O acesso terminou.');
});
