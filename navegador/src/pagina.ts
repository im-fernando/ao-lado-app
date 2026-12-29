import { type Action, Bar } from './barra';
import { Drawing, savePicture } from './desenho';
import { control } from './entrada';
import { ControlKey, ImageQuality } from './gerado/message_pb';
import { icon } from './icones';
import { reasonInPortuguese } from './motivo';
import {
  actionRow,
  type ChatLine,
  chat,
  choices,
  connectionQuality,
  elapsed,
  heading,
  monitorMap,
  note,
  panel as makePanel,
  switchRow,
} from './paineis';
import { FilePanel } from './painel';
import { Pointer } from './ponteiro';
import { Frame } from './quadro';
import { type End, type Entry, Session } from './sessao';
import { canDecode } from './video';

/** A tela e os arquivos são conexões separadas, cada uma com o seu passe. */
type Purpose = 'screen' | 'files';
type FromSite =
  | ({ type: 'enter'; purpose: Purpose; computer: string; capabilities: string[] } & Entry)
  | { type: 'refused'; purpose: Purpose; message: string };

const find = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const canvas = find<HTMLCanvasElement>('screen');
const pointer = new Pointer(canvas);
const frame = new Frame(find('area'), canvas);

const scheme = location.protocol === 'https:' ? 'wss' : 'ws';
const server = {
  rendezvous: `${scheme}://${location.host}/ws/id`,
  relay: `${scheme}://${location.host}/ws/relay`,
  key: import.meta.env.VITE_AO_LADO_KEY ?? '',
};
/** Quantas vezes volta sozinho antes de perguntar. A conta zera quando a imagem volta. */
const RETRIES = [500, 2_000, 5_000];
/** Quem só mexe com arquivos entra direto neles. O site diz isto no endereço. */
const onlyFiles = location.hash === '#arquivos';

let session: Session | undefined;
let release: (() => void) | undefined;
let drawing: Drawing | undefined;
let capabilities: string[] = [];
let computer = '';
let retries = 0;
let copied: string | undefined;
/** Continua contando quando a conexão cai e volta: é o mesmo atendimento. */
let since = 0;
let conversation: ChatLine[] = [];
let unread = 0;
// O que a pessoa escolheu vale também depois de a conexão cair e voltar.
const chosen = { quality: ImageQuality.Balanced, clipboard: true, viewOnly: false };

const askFor = (purpose: Purpose) =>
  window.parent.postMessage({ type: 'ask', purpose }, location.origin);
const rights = () => ({
  send: capabilities.includes('send-files'),
  take: capabilities.includes('take-files'),
});

const files = new FilePanel(
  find('panel'),
  () => askFor('files'),
  onlyFiles
    ? undefined
    : () => {
        paint();
        canvas.focus();
      },
);
const bar = new Bar(
  { bar: find('bar'), tab: find('tab'), sheet: find('sheet-of-panels') },
  {
    onExitFull: () => void document.exitFullscreen(),
    onClose: () => canvas.focus(),
  },
);

function cover(text?: string, choicesShown = false) {
  find('cover').hidden = text === undefined;
  find('frame').hidden = text !== undefined;
  find('state').textContent = text ?? '';
  find('choices').hidden = !choicesShown;
  if (choicesShown) find('again').focus();
  paint();
}

/** Tudo em volta da imagem sai do estado de agora: chame depois de qualquer mudança. */
function paint() {
  const ready = session !== undefined && find('cover').hidden;
  const title = !ready
    ? computer
    : drawing?.marks.active
      ? `Desenhando em ${computer}`
      : session?.controls && !session.viewOnly
        ? `Você está em ${computer}`
        : `Só vendo ${computer}`;
  find('label').replaceChildren(icon('monitor'), title);
  find('hint').hidden = !drawing?.marks.active;
  find('status').hidden = !ready;
  bar.show(ready ? actions() : waitingActions(), title);
}

const leaveAction: Action = {
  id: 'leave',
  label: 'Encerrar',
  icon: 'x',
  danger: true,
  onTap: () => leave(),
};
const waitingActions = (): Action[] =>
  onlyFiles
    ? [leaveAction]
    : find('choices').hidden
      ? [{ ...leaveAction, label: 'Cancelar' }]
      : [];

function actions(): Action[] {
  const s = session as Session;
  const { send, take } = rights();
  const list: Action[] = [
    s.controls
      ? {
          id: 'control',
          label: 'Controlar',
          icon: 'control',
          active: !drawing?.marks.active && !s.viewOnly,
          onTap: () => {
            if (drawing?.marks.active) return drawing.toggle();
            s.viewOnly = chosen.viewOnly = !s.viewOnly;
            paint();
            canvas.focus();
          },
        }
      : { id: 'control', label: 'Só ver', icon: 'eye', active: !drawing?.marks.active },
  ];
  if (capabilities.includes('draw')) {
    list.push({
      id: 'draw',
      label: 'Marcar',
      icon: 'pen',
      ...(drawing
        ? { active: drawing.marks.active, onTap: () => drawing?.toggle() }
        : {
            panel: () =>
              makePanel(
                'Marcar',
                note(
                  'Este computador não mostra desenhos. Se o Ao Lado de lá é antigo, atualize e entre de novo.',
                ),
              ),
          }),
    });
  }
  if (s.controls) {
    list.push({ id: 'keyboard', label: 'Teclado', icon: 'keyboard', panel: () => keyboard(s) });
  }
  if (send || take) {
    list.push({
      id: 'files',
      label: 'Arquivos',
      icon: 'folder',
      active: files.isOpen,
      onTap: () => {
        if (files.isOpen) return files.close();
        files.show();
        paint();
      },
    });
  }
  list.push({ id: 'chat', label: 'Conversa', icon: 'chat', badge: unread, panel: () => talk(s) });
  if (s.displays.length > 1) {
    list.push({
      id: 'displays',
      label: `Telas (${s.displays.length})`,
      icon: 'monitor',
      panel: () => displays(s),
    });
  }
  list.push({ id: 'size', label: 'Tamanho', icon: 'size', panel: () => size(s) });
  if (document.fullscreenEnabled) {
    list.push({ id: 'full', label: 'Tela cheia', icon: 'full', onTap: goFull });
  }
  list.push({ id: 'more', label: 'Mais', icon: 'more', panel: () => more(s) }, leaveAction);
  return list;
}

function keyboard(s: Session) {
  const act = (what: () => void) =>
    s.viewOnly
      ? undefined
      : () => {
          bar.close();
          what();
        };
  return makePanel(
    'Teclado',
    s.platform === 'Mac OS'
      ? undefined
      : actionRow(
          'Ctrl + Alt + Del',
          'command',
          act(() => s.press(ControlKey.CtrlAltDel)),
        ),
    actionRow(
      'Bloquear a tela de lá',
      'lock',
      act(() => s.press(ControlKey.LockScreen)),
    ),
    actionRow(
      'Colar digitando',
      'type',
      act(() => void typeClipboard(s)),
      'Para campos que não aceitam colar',
    ),
  );
}

async function typeClipboard(s: Session) {
  try {
    const text = await navigator.clipboard.readText();
    if (text) s.type(text);
  } catch {
    // O navegador perguntou e a pessoa não deixou.
  }
}

function talk(s: Session) {
  if (unread > 0) {
    unread = 0;
    queueMicrotask(paint);
  }
  return chat(conversation, computer, (text) => {
    s.say(text);
    conversation.push({ mine: true, text });
    // Abre de novo, com a mensagem na lista e o campo vazio.
    bar.reopen('chat');
  });
}

const displays = (s: Session) =>
  makePanel(
    'Monitores de lá',
    note('Na mesma posição em que estão na mesa'),
    monitorMap(s.displays, s.current, (i) => {
      s.watch(i);
      bar.close();
    }),
  );

const size = (s: Session) =>
  makePanel(
    'Tamanho e imagem',
    choices(
      'tamanho',
      frame.isActualSize,
      [
        [false, 'Caber na janela'],
        [true, 'Tamanho real', 'Sem reduzir: role para ver o resto'],
      ],
      (actual) => {
        frame.isActualSize = actual;
      },
    ),
    heading('O que importa mais'),
    choices(
      'qualidade',
      chosen.quality,
      [
        [ImageQuality.Best, 'Nitidez', 'Letra miúda e desenho'],
        [ImageQuality.Balanced, 'Equilíbrio'],
        [ImageQuality.Low, 'Rapidez', 'Para internet fraca'],
      ],
      (quality) => {
        s.quality = chosen.quality = quality;
      },
    ),
  );

const more = (s: Session) =>
  makePanel(
    'Outras opções',
    s.controls
      ? switchRow('Copiar aqui e colar lá', 'copy', chosen.clipboard, (on) => {
          s.sharesClipboard = chosen.clipboard = on;
        })
      : undefined,
    actionRow('Foto da tela', 'camera', () => {
      bar.close();
      savePicture(canvas);
    }),
    actionRow('Atualizar a imagem', 'reload', () => {
      bar.close();
      s.refresh();
    }),
  );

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
  computer = message.computer;
  find('name').textContent = computer;
  document.title = `${computer} · Ao Lado`;
  files.allow(rights());
  if (message.purpose === 'files') return files.enter(server, message);
  leaveSession();
  const opened = new Session(canvas, {
    onReady: () => {
      retries = 0;
      since ||= Date.now();
      opened.viewOnly = chosen.viewOnly;
      if (chosen.quality !== ImageQuality.Balanced) opened.quality = chosen.quality;
      if (!chosen.clipboard) opened.sharesClipboard = false;
      release = control(opened, canvas, () => chosen.clipboard);
      if (opened.showsMarks && capabilities.includes('draw')) {
        const sides = { left: find('left'), right: find('right') };
        drawing = new Drawing(opened, canvas, sides, (active) => {
          paint();
          if (!active) canvas.focus();
        });
      }
      cover();
      canvas.focus();
    },
    onDisplays: paint,
    onControl: paint,
    onCursor: (cursor) =>
      typeof cursor === 'string' ? pointer.use(cursor) : pointer.learn(cursor),
    onCopied: (text) => {
      copied = text;
      void writeCopied();
    },
    onChat: (text) => {
      conversation.push({ mine: false, text });
      if (bar.isOpen !== 'chat') unread += 1;
      paint();
    },
    onEnd: ended,
  });
  session = opened;
  void opened.open(server, message);
}

function leaveSession() {
  drawing?.close();
  drawing = undefined;
  release?.();
  release = undefined;
  session?.close();
  session = undefined;
}

function ended({ reason, dropped }: End) {
  leaveSession();
  bar.close();
  const wait = RETRIES[retries];
  if (dropped && wait !== undefined) {
    retries += 1;
    cover('A conexão caiu. Entrando de novo…');
    setTimeout(() => askFor('screen'), wait);
    return;
  }
  // Quem foi tirado de lá sai também dos arquivos.
  files.end();
  since = 0;
  conversation = [];
  unread = 0;
  cover(reasonInPortuguese(reason), true);
}

window.addEventListener('message', (event: MessageEvent<FromSite>) => {
  if (event.origin !== location.origin || event.source !== window.parent) return;
  if (event.data.type === 'enter') enter(event.data);
  else if (event.data.type !== 'refused') return;
  else if (event.data.purpose === 'files') files.refused(event.data.message);
  else cover(event.data.message, true);
});

let warned = false;
function leave() {
  if (files.busy && !warned) {
    warned = true;
    files.show();
    files.say('Ainda há arquivos indo ou vindo. Clique em Encerrar de novo para parar.');
    paint();
    return;
  }
  leaveSession();
  files.end();
  window.parent.postMessage({ type: 'leave' }, location.origin);
}
find('back').onclick = leave;
find('again').onclick = () => {
  retries = 0;
  cover('Entrando…');
  askFor('screen');
};

function goFull() {
  void document.documentElement.requestFullscreen({ navigationUI: 'hide' }).catch(() => {});
}
document.addEventListener('fullscreenchange', () => {
  const full = document.fullscreenElement !== null;
  document.body.classList.toggle('full', full);
  if (full) bar.wake();
  // Só em tela cheia o navegador entrega Alt+Tab, a tecla Windows e o Esc.
  // Ele só aceita o pedido da página de cima, que é a do site e tem a mesma origem.
  const { keyboard } = window.parent.navigator as {
    keyboard?: { lock(): Promise<void>; unlock(): void };
  };
  if (full) void keyboard?.lock().catch(() => {});
  else keyboard?.unlock();
  paint();
  canvas.focus();
});
for (const type of ['pointerdown', 'keydown']) {
  window.addEventListener(type, () => void writeCopied(), true);
}
setInterval(() => {
  find('quality').textContent = connectionQuality(session?.delay ?? 0);
  find('elapsed').textContent = since ? elapsed(Date.now() - since) : '';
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
  void files.drop(event.dataTransfer);
  if (files.isOpen) return;
  files.show();
  paint();
});

find('screen-icon').append(icon('monitor'));
find('signal').append(icon('signal'));
paint();
if (onlyFiles) {
  document.body.classList.add('only-files');
  files.show();
} else if (!(await canDecode())) {
  cover('Este navegador não consegue mostrar a tela. Use o Chrome ou o Edge atualizados.', false);
} else askFor('screen');
