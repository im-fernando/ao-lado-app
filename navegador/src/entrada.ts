/** Liga o mouse e o teclado da página ao computador de lá. Devolve como desligar. */
import { ControlKey } from './gerado/message_pb';
import { buttonMask, MOVE, toRemote, WHEEL } from './mouse';
import type { Session } from './sessao';
import { isText, position } from './teclas';

/** O texto chega lá num caminho e a tecla em outro: a tecla espera o texto estar no lugar. */
const PASTE_WAIT = 120;

/** O Alt antes do Ctrl: sozinho, ele abriria o menu da janela de lá. */
const LIFTED = ['AltLeft', 'AltRight', 'ControlLeft', 'ControlRight', 'ShiftLeft', 'ShiftRight'];

/** As travas daqui. Sem elas, o programa de lá desligaria o Caps Lock e o Num Lock dele. */
export const locksOf = (event: KeyboardEvent | MouseEvent): ControlKey[] => [
  ...(event.getModifierState('CapsLock') ? [ControlKey.CapsLock] : []),
  ...(event.getModifierState('NumLock') ? [ControlKey.NumLock] : []),
];

export function control(
  session: Session,
  canvas: HTMLCanvasElement,
  /** A pessoa deixou o que copia aqui ir para lá. */
  shares: () => boolean = () => true,
  /** Vai a letra que sai daqui, e não a posição da tecla. */
  byLetter: () => boolean = () => false,
  /** O Ctrl da direita faz o papel da tecla Windows, que o Linux não entrega ao navegador. */
  rightIsMeta: () => boolean = () => false,
): () => void {
  const stop = new AbortController();
  const on = { signal: stop.signal };
  const pressed = new Map<string, number>();
  /** Seguros aqui, mas soltos lá para a letra sair limpa. */
  const lifted = new Map<string, number>();
  // Só num campo de texto o navegador junta o acento com a letra.
  const field = document.createElement('textarea');
  field.id = 'typing';
  field.tabIndex = -1;
  field.inputMode = 'none';
  field.autocapitalize = 'off';
  field.autocomplete = 'off';
  field.spellcheck = false;
  field.ariaLabel = canvas.ariaLabel;
  canvas.after(field);
  const focus = () => (byLetter() ? field : canvas).focus({ preventScroll: true });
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
      focus();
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
        if (down) hold();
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

  /** As travas daqui, como a última tecla as mostrou. */
  let locks: ControlKey[] = [];
  const put = (codes: Iterable<number>, down: boolean) => {
    const now = locks;
    for (const code of codes) inOrder(() => session.key(code, down, now));
  };
  /** Aperta de novo lá o que a letra soltou: Shift+A e depois Shift+seta. */
  const hold = () => {
    put(lifted.values(), true);
    for (const [name, code] of lifted) pressed.set(name, code);
    lifted.clear();
  };
  const write = (text: string) => {
    for (const name of LIFTED) {
      const code = pressed.get(name);
      if (code === undefined) continue;
      pressed.delete(name);
      lifted.set(name, code);
      put([code], false);
    }
    const now = locks;
    inOrder(() => session.write(text, now));
  };
  /** Veio um acento, e a próxima letra se junta a ele no campo. */
  let accent = false;
  /** O AltGr apertado: só escolhe a letra, e não existe lá. */
  let graph = '';
  /**
   * O GNOME fica com a tecla Super, e aqui só chega a letra que veio com ela. Se o aviso de que ela
   * foi solta também não vier, a próxima tecla sem ela resolve.
   */
  const followMeta = ({ code, metaKey }: KeyboardEvent) => {
    if (/^Meta/.test(code)) return;
    const has = pressed.has('MetaLeft') || pressed.has('MetaRight');
    const meta = position('MetaLeft', session.platform);
    if (metaKey === has || meta === undefined) return;
    if (metaKey) {
      pressed.set('MetaLeft', meta);
      return put([meta], true);
    }
    for (const name of ['MetaLeft', 'MetaRight']) {
      const held = pressed.get(name);
      if (held !== undefined) put([held], false);
      pressed.delete(name);
    }
  };
  /** Devolve se a tecla já teve destino. */
  const letter = (event: KeyboardEvent, down: boolean): boolean => {
    const { code, key } = event;
    if (!down) {
      if (code === graph) graph = '';
      else if (pressed.has(code)) return false;
      lifted.delete(code);
      event.preventDefault();
      return true;
    }
    if (key === 'AltGraph' || (code === 'AltRight' && /^Mac/.test(navigator.platform))) {
      graph = code;
      // O Windows aperta um Ctrl antes do AltGr, e lá ele viraria atalho.
      const control = pressed.get('ControlLeft');
      if (control !== undefined) put([control], false);
      pressed.delete('ControlLeft');
      lifted.delete('ControlLeft');
    }
    if (code === graph || (graph && code === 'ControlLeft')) {
      event.preventDefault();
      return true;
    }
    // O navegador ainda está juntando: quem responde é o campo.
    if (event.isComposing || key === 'Process') return true;
    const chooses = graph !== '' || event.getModifierState('AltGraph');
    if (!chooses && (event.ctrlKey || event.altKey || event.metaKey)) return false;
    if (key === 'Dead' || key === 'Compose') {
      accent = true;
      return true;
    }
    if (accent && code === 'Backspace') {
      // Apaga só o acento, que ainda não foi.
      accent = false;
      return true;
    }
    if (!isText(code, key, accent)) return false;
    if (accent) return true;
    event.preventDefault();
    write(key);
    return true;
  };

  for (const target of [canvas, field] as HTMLElement[]) {
    for (const type of ['keydown', 'keyup'] as const) {
      target.addEventListener(
        type,
        (event) => {
          const down = type === 'keydown';
          const now = locksOf(event);
          locks = now;
          if (down) followMeta(event);
          if (byLetter() && letter(event, down)) return;
          const swaps = event.code === 'ControlRight' && rightIsMeta();
          const code = position(swaps ? 'MetaLeft' : event.code, session.platform);
          if (code === undefined) return;
          const asMeta = rightIsMeta() && pressed.has('ControlRight');
          const pastes = down && !event.repeat && event.ctrlKey && !asMeta && event.code === 'KeyV' && shares();
          if (pastes) {
            // Deixa o navegador colar: é o `paste` que entrega o texto daqui, sem pedir permissão.
            held ??= [];
            clearTimeout(pasting);
            pasting = window.setTimeout(release, 30);
          } else event.preventDefault();
          // Segurar mais um modificador não traz de volta os outros: a letra pode vir em seguida.
          if (down && !/^(Shift|Control|Alt|Meta)/.test(event.code)) hold();
          lifted.delete(event.code);
          if (down) pressed.set(event.code, code);
          else pressed.delete(event.code);
          inOrder(() => session.key(code, down, now));
        },
        on,
      );
    }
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
  const typed = (text: string | null) => {
    accent = false;
    field.value = '';
    if (text) write(text);
  };
  field.addEventListener(
    'input',
    (event) => {
      const { isComposing, inputType, data } = event as InputEvent;
      if (!isComposing) typed(inputType === 'insertText' ? data : null);
    },
    on,
  );
  field.addEventListener('compositionend', (event) => typed(event.data), on);
  // Sair com a tecla apertada deixaria o Alt preso lá.
  const letGo = () => {
    clearTimeout(pasting);
    release();
    for (const code of pressed.values()) session.key(code, false, []);
    pressed.clear();
    lifted.clear();
    accent = false;
    graph = '';
    field.value = '';
  };
  canvas.addEventListener('blur', letGo, on);
  field.addEventListener('blur', letGo, on);
  canvas.addEventListener('focus', focus, on);
  return () => {
    letGo();
    stop.abort();
    field.remove();
  };
}
