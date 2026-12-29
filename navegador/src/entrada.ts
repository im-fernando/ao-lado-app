/** Liga o mouse e o teclado da página ao computador de lá. Devolve como desligar. */
import { ControlKey } from './gerado/message_pb';
import { buttonMask, MOVE, toRemote, WHEEL } from './mouse';
import type { Session } from './sessao';
import { position } from './teclas';

/** O texto chega lá num caminho e a tecla em outro: a tecla espera o texto estar no lugar. */
const PASTE_WAIT = 120;

export function control(
  session: Session,
  canvas: HTMLCanvasElement,
  /** A pessoa deixou o que copia aqui ir para lá. */
  shares: () => boolean = () => true,
): () => void {
  const stop = new AbortController();
  const on = { signal: stop.signal };
  const pressed = new Map<string, number>();
  let last = { x: 0, y: 0 };
  let moving = false;

  const at = (event: MouseEvent) => {
    if (session.display) {
      last = toRemote(
        event.clientX,
        event.clientY,
        canvas.getBoundingClientRect(),
        session.display,
      );
    }
    return last;
  };
  const move = (event: PointerEvent) => {
    at(event);
    if (moving) return;
    moving = true;
    // Um por quadro: o mouse manda centenas por segundo, e só o último lugar importa.
    requestAnimationFrame(() => {
      moving = false;
      session.mouse(MOVE, last.x, last.y);
    });
  };
  canvas.addEventListener('pointermove', move, on);
  canvas.addEventListener(
    'pointerdown',
    (event) => {
      canvas.focus();
      // Arrastar para fora da tela continua valendo, e soltar lá fora também.
      canvas.setPointerCapture(event.pointerId);
    },
    on,
  );
  for (const [type, down] of [
    ['mousedown', true],
    ['mouseup', false],
  ] as const) {
    canvas.addEventListener(
      type,
      (event) => {
        event.preventDefault();
        const { x, y } = at(event);
        session.mouse(buttonMask(event.button, down), x, y);
      },
      on,
    );
  }
  canvas.addEventListener('contextmenu', (event) => event.preventDefault(), on);
  canvas.addEventListener(
    'wheel',
    (event) => {
      event.preventDefault();
      session.mouse(WHEEL, -Math.sign(event.deltaX), -Math.sign(event.deltaY));
    },
    { ...on, passive: false },
  );

  // Enquanto uma colagem espera, as teclas seguintes esperam atrás dela, na ordem.
  let held: (() => void)[] | undefined;
  const inOrder = (send: () => void) => {
    if (held) held.push(send);
    else send();
  };
  const release = () => {
    const waiting = held ?? [];
    held = undefined;
    for (const send of waiting) send();
  };
  let pasting = 0;

  for (const type of ['keydown', 'keyup'] as const) {
    canvas.addEventListener(
      type,
      (event) => {
        const code = position(event.code, session.platform);
        if (code === undefined) return;
        const down = type === 'keydown';
        const locks = [
          ...(event.getModifierState('CapsLock') ? [ControlKey.CapsLock] : []),
          ...(event.getModifierState('NumLock') ? [ControlKey.NumLock] : []),
        ];
        const pastes = down && !event.repeat && event.ctrlKey && event.code === 'KeyV' && shares();
        if (pastes) {
          // Deixa o navegador colar: é o `paste` que entrega o texto daqui, sem pedir permissão.
          held ??= [];
          clearTimeout(pasting);
          pasting = window.setTimeout(release, 30);
        } else event.preventDefault();
        if (down) pressed.set(event.code, code);
        else pressed.delete(event.code);
        inOrder(() => session.key(code, down, locks));
      },
      on,
    );
  }
  document.addEventListener(
    'paste',
    (event) => {
      const text = event.clipboardData?.getData('text/plain');
      if (!held || !text) return;
      event.preventDefault();
      session.copy(text);
      clearTimeout(pasting);
      pasting = window.setTimeout(release, PASTE_WAIT);
    },
    on,
  );
  // Sair com a tecla apertada deixaria o Alt preso lá.
  const letGo = () => {
    clearTimeout(pasting);
    release();
    for (const code of pressed.values()) session.key(code, false, []);
    pressed.clear();
  };
  canvas.addEventListener('blur', letGo, on);
  return () => {
    letGo();
    stop.abort();
  };
}
