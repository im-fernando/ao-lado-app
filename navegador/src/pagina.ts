import { control } from './entrada';
import { reasonInPortuguese } from './motivo';
import { Pointer } from './ponteiro';
import { type End, type Entry, Session } from './sessao';
import { canDecode } from './video';

type FromSite =
  | ({ type: 'enter'; computer: string } & Entry)
  | { type: 'refused'; message: string };

const find = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const canvas = document.querySelector('canvas') as HTMLCanvasElement;
const header = document.querySelector('header') as HTMLElement;
const displays = find<HTMLSelectElement>('display');
const pointer = new Pointer(canvas);

const scheme = location.protocol === 'https:' ? 'wss' : 'ws';
const server = {
  rendezvous: `${scheme}://${location.host}/ws/id`,
  relay: `${scheme}://${location.host}/ws/relay`,
  key: import.meta.env.VITE_AO_LADO_KEY ?? '',
};
/** Quantas vezes volta sozinho antes de perguntar. A conta zera quando a imagem volta. */
const RETRIES = [500, 2_000, 5_000];

let session: Session | undefined;
let release: (() => void) | undefined;
let retries = 0;
let copied: string | undefined;

function cover(text?: string, choices = false) {
  find('cover').hidden = text === undefined;
  find('state').textContent = text ?? '';
  find('choices').hidden = !choices;
  if (choices) find('again').focus();
}

const tellSite = (type: 'ask' | 'leave') => window.parent.postMessage({ type }, location.origin);

function showDisplays() {
  const all = session?.displays ?? [];
  displays.hidden = all.length < 2;
  displays.replaceChildren(...all.map((_, i) => new Option(`Monitor ${i + 1}`, String(i))));
  displays.value = String(session?.current ?? 0);
}

/** Alguns navegadores só deixam escrever logo depois de um clique: o que falhou espera o próximo. */
async function writeCopied() {
  if (copied === undefined) return;
  const text = copied;
  try {
    await navigator.clipboard.writeText(text);
    if (copied === text) copied = undefined;
  } catch {}
}

function enter(message: Extract<FromSite, { type: 'enter' }>) {
  leaveSession();
  find('name').textContent = message.computer;
  document.title = `${message.computer} · Ao Lado`;
  const opened = new Session(canvas, {
    onReady: () => {
      retries = 0;
      cover();
      showDisplays();
      find('cad').hidden = !opened.controls || opened.platform !== 'Windows';
      release = control(opened, canvas);
      canvas.focus();
    },
    onDisplays: showDisplays,
    onControl: () => {
      find('cad').hidden = !opened.controls || opened.platform !== 'Windows';
    },
    onCursor: (cursor) =>
      typeof cursor === 'string' ? pointer.use(cursor) : pointer.learn(cursor),
    onCopied: (text) => {
      copied = text;
      void writeCopied();
    },
    onEnd: ended,
  });
  session = opened;
  void opened.open(server, message);
}

function leaveSession() {
  release?.();
  release = undefined;
  session?.close();
  session = undefined;
}

function ended({ reason, dropped }: End) {
  leaveSession();
  const wait = RETRIES[retries];
  if (dropped && wait !== undefined) {
    retries += 1;
    cover('A conexão caiu. Entrando de novo…');
    setTimeout(() => tellSite('ask'), wait);
    return;
  }
  cover(reasonInPortuguese(reason), true);
}

window.addEventListener('message', (event: MessageEvent<FromSite>) => {
  if (event.origin !== location.origin || event.source !== window.parent) return;
  if (event.data.type === 'enter') enter(event.data);
  else if (event.data.type === 'refused') cover(event.data.message, true);
});

function leave() {
  leaveSession();
  tellSite('leave');
}
find('leave').onclick = leave;
find('back').onclick = leave;
find('again').onclick = () => {
  retries = 0;
  cover('Entrando…');
  tellSite('ask');
};
find('cad').onclick = () => {
  session?.ctrlAltDel();
  canvas.focus();
};
displays.onchange = () => {
  session?.watch(Number(displays.value));
  canvas.focus();
};
find('full').onclick = () => {
  if (document.fullscreenElement) void document.exitFullscreen();
  else void document.documentElement.requestFullscreen({ navigationUI: 'hide' }).catch(() => {});
};
document.addEventListener('fullscreenchange', () => {
  const full = document.fullscreenElement !== null;
  document.body.classList.toggle('full', full);
  find('full').textContent = full ? 'Sair da tela cheia' : 'Tela cheia';
  // Só em tela cheia o navegador entrega Alt+Tab, a tecla Windows e o Esc.
  // Ele só aceita o pedido da página de cima, que é a do site e tem a mesma origem.
  const { keyboard } = window.parent.navigator as {
    keyboard?: { lock(): Promise<void>; unlock(): void };
  };
  if (full) void keyboard?.lock().catch(() => {});
  else keyboard?.unlock();
  canvas.focus();
});
window.addEventListener('pointermove', (event) => {
  header.classList.toggle('near', event.clientY < (header.matches('.near') ? 60 : 4));
});
for (const type of ['pointerdown', 'keydown']) {
  window.addEventListener(type, () => void writeCopied(), true);
}
setInterval(() => {
  const delay = session?.delay ?? 0;
  find('delay').textContent = delay > 0 ? `${delay} ms` : '';
}, 1_000);
window.addEventListener('pagehide', leaveSession);

if (!(await canDecode())) {
  cover('Este navegador não consegue mostrar a tela. Use o Chrome ou o Edge atualizados.', false);
} else tellSite('ask');
