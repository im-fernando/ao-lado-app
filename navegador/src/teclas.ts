/**
 * Vai a posição da tecla, e não a letra: quem decide a letra é o teclado configurado lá, com acento
 * e tudo, como se a pessoa estivesse na frente dele.
 */
type Position = readonly [windows: number, linux: number];

const ROWS: [start: number, codes: string][] = [
  [0x01, 'Escape Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Digit0 Minus Equal Backspace Tab'],
  [0x10, 'KeyQ KeyW KeyE KeyR KeyT KeyY KeyU KeyI KeyO KeyP BracketLeft BracketRight Enter ControlLeft'],
  [0x1e, 'KeyA KeyS KeyD KeyF KeyG KeyH KeyJ KeyK KeyL Semicolon Quote Backquote ShiftLeft Backslash'],
  [0x2c, 'KeyZ KeyX KeyC KeyV KeyB KeyN KeyM Comma Period Slash ShiftRight NumpadMultiply AltLeft Space CapsLock'],
  [0x3b, 'F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 NumLock ScrollLock'],
  [0x47, 'Numpad7 Numpad8 Numpad9 NumpadSubtract Numpad4 Numpad5 Numpad6 NumpadAdd Numpad1 Numpad2 Numpad3 Numpad0 NumpadDecimal'],
];

const POSITIONS = new Map<string, Position>();
for (const [start, codes] of ROWS) {
  // Até aqui o Linux numera igual ao teclado de PC, oito acima.
  codes.split(' ').forEach((code, i) => POSITIONS.set(code, [start + i, start + i + 8]));
}
for (const [code, windows, linux] of [
  ['IntlBackslash', 0x56, 94],
  ['F11', 0x57, 95],
  ['F12', 0x58, 96],
  ['IntlRo', 0x73, 97],
  ['NumpadComma', 0x7e, 129],
  ['NumpadEnter', 0xe01c, 104],
  ['ControlRight', 0xe01d, 105],
  ['NumpadDivide', 0xe035, 106],
  ['PrintScreen', 0xe037, 107],
  ['AltRight', 0xe038, 108],
  ['Home', 0xe047, 110],
  ['ArrowUp', 0xe048, 111],
  ['PageUp', 0xe049, 112],
  ['ArrowLeft', 0xe04b, 113],
  ['ArrowRight', 0xe04d, 114],
  ['End', 0xe04f, 115],
  ['ArrowDown', 0xe050, 116],
  ['PageDown', 0xe051, 117],
  ['Insert', 0xe052, 118],
  ['Delete', 0xe053, 119],
  ['MetaLeft', 0xe05b, 133],
  ['MetaRight', 0xe05c, 134],
  ['ContextMenu', 0xe05d, 135],
] as const) {
  POSITIONS.set(code, [windows, linux]);
}

export function position(code: string, platform: string): number | undefined {
  return POSITIONS.get(code)?.[platform === 'Windows' ? 0 : 1];
}

/** Os que o navegador ou o sistema daqui costumam segurar. */
export const SHORTCUTS: [label: string, codes: string[], what: string][] = [
  ['Windows', ['MetaLeft'], 'Menu Iniciar'],
  ['Alt + Tab', ['AltLeft', 'Tab'], 'Janela anterior'],
  ['Windows + R', ['MetaLeft', 'KeyR'], 'Executar'],
  ['Windows + E', ['MetaLeft', 'KeyE'], 'Pastas'],
  ['Windows + D', ['MetaLeft', 'KeyD'], 'Área de trabalho'],
  ['Alt + F4', ['AltLeft', 'F4'], 'Fechar a janela'],
  ['Ctrl + Shift + Esc', ['ControlLeft', 'ShiftLeft', 'Escape'], 'Gerenciador de Tarefas'],
];

/** O que vai como letra. O resto, e o teclado numérico, vai como tecla. */
export function isText(code: string, key: string, accent: boolean): boolean {
  // Botão e caixinha do Windows só atendem o espaço de verdade.
  if (code === 'Space' && !accent) return false;
  return /^.$/u.test(key) && !/^Numpad(?!Comma)/.test(code);
}
