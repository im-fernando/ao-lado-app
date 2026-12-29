/** Liga o mouse e o teclado da página ao computador de lá. Devolve como desligar. */
import { buttonMask, MOVE, toRemote, WHEEL } from './mouse';
import type { Session } from './sessao';
import { position } from './teclas';

export function control(session: Session, canvas: HTMLCanvasElement): () => void {
  const stop = new AbortController();
  const on = { signal: stop.signal };
  const pressed = new Map<string, number>();
  let last = { x: 0, y: 0 };
  let moving = false;

  const at = (event: MouseEvent) => {
    const display = session.peer?.displays[session.peer.currentDisplay];
    if (display) {
      last = toRemote(event.clientX, event.clientY, canvas.getBoundingClientRect(), display);
    }
    return last;
  };
  canvas.addEventListener(
    'pointermove',
    (event) => {
      at(event);
      if (moving) return;
      moving = true;
      // Um por quadro: o mouse manda centenas por segundo, e só o último lugar importa.
      requestAnimationFrame(() => {
        moving = false;
        session.mouse(MOVE, last.x, last.y);
      });
    },
    on,
  );
  canvas.addEventListener(
    'pointerdown',
    (event) => {
      event.preventDefault();
      canvas.focus();
      // Arrastar para fora da tela continua valendo, e soltar lá fora também.
      canvas.setPointerCapture(event.pointerId);
    },
    on,
  );
  for (const [type, down] of [['mousedown', true], ['mouseup', false]] as const) {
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
  for (const type of ['keydown', 'keyup'] as const) {
    canvas.addEventListener(
      type,
      (event) => {
        const code = position(event.code, session.peer?.platform ?? '');
        if (code === undefined) return;
        event.preventDefault();
        const down = type === 'keydown';
        if (down) pressed.set(event.code, code);
        else pressed.delete(event.code);
        session.key(code, down);
      },
      on,
    );
  }
  // Sair com a tecla apertada deixaria o Alt preso lá.
  const release = () => {
    for (const code of pressed.values()) session.key(code, false);
    pressed.clear();
  };
  canvas.addEventListener('blur', release, on);
  return () => {
    release();
    stop.abort();
  };
}
