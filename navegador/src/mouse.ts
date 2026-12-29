/** As máscaras do motor (`src/common.rs`): o tipo nos três bits de baixo, o botão acima. */
export const MOVE = 0;
const DOWN = 1;
const UP = 2;
export const WHEEL = 3;
/** Botão do navegador → botão do motor: esquerdo, do meio, direito, voltar, avançar. */
const BUTTONS = [1, 4, 2, 8, 16];

export const buttonMask = (button: number, down: boolean) =>
  ((BUTTONS[button] ?? 0) << 3) | (down ? DOWN : UP);

type Box = { left: number; top: number; width: number; height: number };
type Display = { x: number; y: number; width: number; height: number };

/** Do ponto na página para o ponto na tela de lá, que pode não começar em zero. */
export function toRemote(clientX: number, clientY: number, box: Box, display: Display) {
  const along = (at: number, start: number, size: number, remote: number) =>
    Math.min(remote - 1, Math.max(0, Math.floor(((at - start) / size) * remote)));
  return {
    x: display.x + along(clientX, box.left, box.width, display.width),
    y: display.y + along(clientY, box.top, box.height, display.height),
  };
}
