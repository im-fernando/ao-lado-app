import { Drawing } from './desenho';
import { control } from './entrada';
import { reasonInPortuguese } from './motivo';
import { FilePanel } from './painel';
import { Pointer } from './ponteiro';
import { type End, type Entry, Session } from './sessao';
import { canDecode } from './video';

/** A tela e os arquivos são conexões separadas, cada uma com o seu passe. */
type Purpose = 'screen' | 'files';
type FromSite =
  | ({ type: 'enter'; purpose: Purpose; computer: string; capabilities: string[] } & Entry)
  | { type: 'refused'; purpose: Purpose; message: string };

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
let drawing: Drawing | undefined;
let capabilities: string[] = [];
/** Quem só mexe com arquivos entra direto neles. O site diz isto no endereço. */
const onlyFiles = location.hash === '#arquivos';

function cover(text?: string, choices = false) {
  find('cover').hidden = text === undefined;
  find('state').textContent = text ?? '';
  find('choices').hidden = !choices;
  if (choices) find('again').focus();
}

const askFor = (purpose: Purpose) =>
  window.parent.postMessage({ type: 'ask', purpose }, location.origin);

const panel = new FilePanel(
  find('panel'),
  () => askFor('files'),
  onlyFiles
    ? undefined
    : () => {
        find('files').ariaPressed = 'false';
        canvas.focus();
      },
);
const rights = () => ({
  send: capabilities.includes('send-files'),
  take: capabilities.includes('take-files'),
});

function openFiles() {
  find('files').ariaPressed = 'true';
  panel.show();
}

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
  capabilities = message.capabilities;
  panel.allow(rights());
  if (message.purpose === 'files') {
    find('name').textContent = message.computer;
    document.title = `${message.computer} · Ao Lado`;
    panel.enter(server, message);
    return;
  }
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
      find('files').hidden = !rights().send && !rights().take;
      if (opened.showsMarks && capabilities.includes('draw')) {
        find('draw').hidden = false;
        drawing = new Drawing(opened, canvas, (active) => {
          find('draw').ariaPressed = String(active);
          if (!active) canvas.focus();
        });
      }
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
  drawing?.close();
  drawing = undefined;
  find('draw').hidden = true;
  find('draw').ariaPressed = 'false';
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
    setTimeout(() => askFor('screen'), wait);
    return;
  }
  // Quem foi tirado de lá sai também dos arquivos.
  panel.end();
  find('files').hidden = true;
  cover(reasonInPortuguese(reason), true);
}

window.addEventListener('message', (event: MessageEvent<FromSite>) => {
  if (event.origin !== location.origin || event.source !== window.parent) return;
  if (event.data.type === 'enter') enter(event.data);
  else if (event.data.type !== 'refused') return;
  else if (event.data.purpose === 'files') panel.refused(event.data.message);
  else cover(event.data.message, true);
});

let warned = false;
function leave() {
  if (panel.busy && !warned) {
    warned = true;
    if (!panel.isOpen) openFiles();
    panel.say('Ainda há arquivos indo ou vindo. Clique em Sair de novo para parar.');
    return;
  }
  leaveSession();
  panel.end();
  window.parent.postMessage({ type: 'leave' }, location.origin);
}
find('leave').onclick = leave;
find('back').onclick = leave;
find('again').onclick = () => {
  retries = 0;
  cover('Entrando…');
  askFor('screen');
};
find('draw').onclick = () => drawing?.toggle();
find('files').onclick = () => (panel.isOpen ? panel.close() : openFiles());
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

let dragging = 0;
const carriesFiles = (event: DragEvent) =>
  rights().send && (event.dataTransfer?.types.includes('Files') ?? false);
window.addEventListener('dragenter', (event) => {
  if (!carriesFiles(event)) return;
  dragging += 1;
  document.body.classList.add('dropping');
});
window.addEventListener('dragleave', () => {
  dragging = Math.max(0, dragging - 1);
  if (dragging === 0) document.body.classList.remove('dropping');
});
// Sem isto o navegador abriria o arquivo no lugar da tela, e o acesso cairia.
window.addEventListener('dragover', (event) => event.preventDefault());
window.addEventListener('drop', (event) => {
  event.preventDefault();
  dragging = 0;
  document.body.classList.remove('dropping');
  if (!carriesFiles(event) || !event.dataTransfer) return;
  // Primeiro lê o que soltaram: abrir o painel não pode vir antes, a lista some.
  void panel.drop(event.dataTransfer);
  if (!panel.isOpen) openFiles();
});

if (onlyFiles) {
  document.body.classList.add('only-files');
  find('full').hidden = true;
  panel.show();
} else if (!(await canDecode())) {
  cover('Este navegador não consegue mostrar a tela. Use o Chrome ou o Edge atualizados.', false);
} else askFor('screen');
