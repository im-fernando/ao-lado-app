import { type Action, Bar } from './barra';
import { Ahead } from './conexao';
import { Drawing, savePicture } from './desenho';
import { control, locksOf } from './entrada';
import { ControlKey, ImageQuality, PermissionInfo_Permission } from './gerado/message_pb';
import { canRecord, Recording } from './gravacao';
import { icon } from './icones';
import { Waiting } from './espera';
import { isAway, reasonInPortuguese } from './motivo';
import {
  about,
  actionRow,
  type ChatLine,
  chat,
  choices,
  connectionQuality,
  elapsed,
  heading,
  keyGrid,
  monitorMap,
  note,
  type Shortcut,
  panel as makePanel,
  switchRow,
} from './paineis';
import { FilePanel } from './painel';
import { Pointer } from './ponteiro';
import { Privacy } from './privacidade';
import { Frame } from './quadro';
import { SecondTry } from './reserva';
import { bestResolution, inWords, type Size, sameSize, thisMonitor } from './resolucao';
import { type End, type Entry, Session } from './sessao';
import { SHORTCUTS } from './teclas';
import { mark, restart, type Step, times } from './tempos';
import { canDecode } from './video';
import { Call, canTalk, type Line, Speaker } from './voz';

/** O site é da mesma origem e guarda o tema aqui (`lib/theme.ts` de lá). */
function followTheme() {
  try {
    const theme = localStorage.getItem('ao-lado:theme');
    if (theme === 'light' || theme === 'dark') {
      document.documentElement.dataset.theme = theme;
    } else {
      delete document.documentElement.dataset.theme;
    }
  } catch {
    // Sem armazenamento, fica o tema do computador.
  }
}
followTheme();
window.addEventListener('storage', followTheme);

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
/** O que se diz enquanto espera, em cada passo que demora. */
const SAID: Partial<Record<Step, string>> = {
  call: 'Chamando o computador…',
  answered: 'Abrindo a tela…',
  identified: 'Abrindo a tela…',
};
const PICTURE_TAKES = 3_000;
/** Quantas vezes volta sozinho antes de perguntar. A conta zera quando a imagem volta. */
const RETRIES = [500, 2_000, 5_000];
/** Quem só mexe com arquivos entra direto neles. O site diz isto no endereço. */
const onlyFiles = location.hash === '#arquivos';
const COMMIT: string | undefined = import.meta.env.VITE_AO_LADO_COMMIT;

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
const chosen = {
  quality: ImageQuality.Balanced,
  clipboard: true,
  viewOnly: false,
  lockOnExit: false,
  /** As teclas vão pela letra, e não pela posição. */
  byLetter: false,
  rightIsMeta: false,
  hears: false,
  together: false,
};

/** O painel está perguntando antes de reiniciar. */
let asksRestart = false;
/** A conexão que cair logo depois disto não é queda: é o computador reiniciando. */
let restartedAt = 0;
const RESTART_TAKES = 3 * 60_000;

const privacy = new Privacy({
  hide: (way, on) => session?.hide(way, on),
  block: (on) => {
    if (session) session.blocksInput = on;
  },
  onChange: () => paint(),
  onProblem: (text) => warn(text),
  onSolved: () => {
    find('warning').hidden = true;
  },
  onTaken: () =>
    ended({
      reason: 'Outra pessoa está neste computador com a tela escondida. Tente mais tarde.',
      dropped: false,
    }),
});

const recording = new Recording(canvas, {
  onChange: () => {
    paintRecording();
    paint();
  },
  onTell: (on) => {
    if (session) session.records = on;
  },
  onCut: (why) => warn(`${why} O que foi gravado até ali está salvo.`),
  onProblem: (text) => warn(text),
});
/** Sem resposta, pode: o outro lado só avisa quando proíbe. */
const mayRecord = (s: Session) =>
  canRecord() && s.permissions.get(PermissionInfo_Permission.Recording) !== false;

function paintRecording() {
  const { state, on } = recording;
  const text = { recording: 'Gravando', saving: 'Salvando…', saved: 'Gravação salva' };
  const said = state in text ? text[state as keyof typeof text] : '';
  find('recording').hidden = !said;
  find('recording').classList.toggle('on', on);
  // Só quando muda: quem ouve a tela não precisa escutar isto a cada segundo.
  if (find('recording-state').textContent !== said) find('recording-state').textContent = said;
  find('recorded').textContent = on ? elapsed(recording.elapsed) : '';
}

const speaker = new Speaker();
const call = new Call({
  onChange: () => {
    paintCall();
    paint();
  },
  onProblem: (text) => warn(text),
});

/** Microfone aberto não pode ficar escondido num painel. */
function paintCall() {
  const text = { idle: '', asking: 'Pedindo o microfone', ringing: 'Chamando…', talking: 'Em chamada' };
  const said = call.state === 'talking' && call.muted ? 'Em chamada, sem microfone' : text[call.state];
  find('call').hidden = !said;
  if (find('call-state').textContent !== said) find('call-state').textContent = said;
  find('called').textContent = call.state === 'talking' ? elapsed(call.elapsed) : '';
}

const callTo = (s: Session): Line => ({
  ask: (at) => s.call(true, at),
  start: () => s.startVoice(),
  send: (data) => s.voice(data),
  hangUp: () => s.call(false),
  // Quem já ouvia o som de lá continua ouvindo depois.
  listen: (on) => {
    s.hears = on || chosen.hears;
  },
});

function calling(s: Session): HTMLElement[] {
  if (!canTalk()) return [];
  if (call.state === 'idle') {
    const allowed = s.permissions.get(PermissionInfo_Permission.Audio) !== false;
    return [
      actionRow(
        'Falar por voz',
        'phone',
        allowed
          ? () => {
              speaker.open();
              void call.start(callTo(s));
            }
          : undefined,
        allowed ? 'Quem está lá precisa atender' : 'Este computador não deixa',
      ),
    ];
  }
  const off = actionRow(call.state === 'talking' ? 'Desligar a chamada' : 'Cancelar a chamada', 'phoneOff', () =>
    call.hangUp(),
  );
  if (call.state !== 'talking') return [off];
  return [
    switchRow('Silenciar meu microfone', 'micOff', call.muted, (on) => {
      call.muted = on;
    }),
    off,
  ];
}

let warning = 0;
/** Fica por cima da imagem, onde a pessoa está olhando. */
function warn(text: string) {
  clearTimeout(warning);
  find('warning').textContent = text;
  find('warning').hidden = false;
  warning = window.setTimeout(() => {
    find('warning').hidden = true;
  }, 10_000);
}

const askFor = (purpose: Purpose, backup: boolean) =>
  window.parent.postMessage({ type: 'ask', purpose, ...(backup && { backup }) }, location.origin);
/** O servidor já vai sendo procurado enquanto a API decide. */
let ahead: Ahead | undefined;
const way = new SecondTry<End>((backup) => {
  restart();
  ahead?.close();
  ahead = new Ahead(server, backup);
  askFor('screen', backup);
});
Object.assign(window, { tempos: times });
const rights = () => ({
  send: capabilities.includes('send-files'),
  take: capabilities.includes('take-files'),
});

const files = new FilePanel(
  find('panel'),
  (backup) => askFor('files', backup),
  onlyFiles
    ? undefined
    : () => {
        paint();
        canvas.focus();
      },
  () => paint(),
  (text) => warn(text),
);
const bar = new Bar(
  { bar: find('bar'), tab: find('tab'), sheet: find('sheet-of-panels') },
  {
    onExitFull: () => void document.exitFullscreen(),
    onClose: () => {
      asksRestart = false;
      canvas.focus();
    },
  },
);

const waiting = new Waiting({
  onTry: () => way.start(),
  onTick: (seconds) => {
    const time = seconds < 60 ? `${seconds} s` : elapsed(seconds * 1_000);
    find('waiting').textContent =
      `Tentando entrar há ${time}. Você entra sozinho quando ele voltar: pode deixar esta aba aberta.`;
    if (seconds === 0) document.title = `Esperando ${computer} · Ao Lado`;
    tellTitle(`Esperando ${computer}`);
  },
  onGiveUp: () => {
    tellTitle(computer);
    cover('Parei de tentar depois de 15 minutos. O computador deve estar desligado.', true);
  },
});
/** Quem foi fazer outra coisa vê pelo nome da aba que a tela abriu. */
const tellTitle = (title: string) =>
  window.parent.postMessage({ type: 'title', title }, location.origin);

function cover(text?: string, choicesShown = false) {
  find('cover').hidden = text === undefined;
  find('frame').hidden = text !== undefined;
  find('state').textContent = text ?? '';
  find('waiting').hidden = !waiting.on;
  find('again').textContent = waiting.on ? 'Tentar agora' : 'Entrar de novo';
  const appeared = choicesShown && find('choices').hidden;
  find('choices').hidden = !choicesShown;
  if (appeared) find('again').focus();
  paint();
}

/** Tudo em volta da imagem sai do estado de agora: chame depois de qualquer mudança. */
function paint() {
  const ready = session !== undefined && find('cover').hidden;
  const title = !ready
    ? computer
    : drawing?.marks.active
      ? `Desenhando em ${computer}`
      : privacy.hidden
        ? `${computer}: tela de lá escondida`
        : session?.controls && !session.viewOnly
        ? `Você está em ${computer}`
        : `Só vendo ${computer}`;
  find('label').replaceChildren(icon(ready && privacy.hidden ? 'eyeOff' : 'monitor'), title);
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
      label: files.progress ? `Arquivos: ${files.progress}` : 'Arquivos',
      icon: 'folder',
      active: files.isOpen,
      onTap: () => {
        if (files.isOpen) return files.close();
        files.show();
        paint();
      },
    });
  }
  list.push({ id: 'chat', label: 'Conversa', icon: 'chat', active: call.state !== 'idle', badge: unread, panel: () => talk(s) });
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
  list.push(
    {
      id: 'more',
      label: 'Mais',
      icon: 'more',
      // Ligado e fora de vista seria fácil de esquecer.
      active: privacy.hidden || privacy.blocked || recording.on,
      panel: () => more(s),
    },
    leaveAction,
  );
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
      : keyGrid([
          ['Ctrl + Alt + Del', 'Tela de segurança', act(() => s.press(ControlKey.CtrlAltDel))],
          ...SHORTCUTS.map(([label, codes, what]): Shortcut => [
            label,
            what,
            s.viewOnly
              ? undefined
              : (event) => {
                  bar.close();
                  s.chord(codes, locksOf(event));
                },
          ]),
        ]),
    document.fullscreenEnabled
      ? note('Em tela cheia, os atalhos do seu teclado já vão direto para lá.')
      : undefined,
    s.platform === 'Mac OS'
      ? undefined
      : switchRow(
          'Ctrl da direita vira tecla Windows',
          'keyboard',
          chosen.rightIsMeta,
          (on) => {
            chosen.rightIsMeta = on;
          },
          'Para quando a sua não chega lá, como no Linux',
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
    heading('Alguma tecla sai errada?'),
    choices(
      'teclas',
      chosen.byLetter,
      [
        [false, 'Pela posição', 'Vale o desenho do teclado de lá'],
        [true, 'Pela letra', 'Sai o que está na sua tecla'],
      ],
      (byLetter) => {
        chosen.byLetter = byLetter;
      },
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
  }, ...calling(s));
}

const displays = (s: Session) =>
  makePanel(
    'Monitores de lá',
    note(
      privacy.locksDisplay
        ? 'Mostre a tela de lá para trocar de monitor'
        : 'Na mesma posição em que estão na mesa',
    ),
    monitorMap(s.displays, s.together ? undefined : s.current, (i) => {
      if (privacy.locksDisplay) return;
      chosen.together = false;
      s.watch(i);
      bar.close();
    }),
    privacy.locksDisplay
      ? undefined
      : choices(
          'monitores',
          s.together,
          [
            [false, 'Um de cada vez'],
            [true, 'Todos juntos', 'Lado a lado, como estão na mesa'],
          ],
          (together) => {
            chosen.together = together;
            if (together) s.watchAll();
            else s.watch(s.current);
            bar.close();
          },
        ),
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
    ...resolution(s),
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

/** Muda o monitor DE LÁ, e por isso diz o que vai fazer. */
function resolution(s: Session): HTMLElement[] {
  const monitor = s.monitor;
  if (!s.controls || s.viewOnly || !monitor) return [];
  const { now, original, available } = monitor;
  const best = bestResolution(available, thisMonitor());
  const change = (to: Size) => () => {
    bar.close();
    s.resize(to);
  };
  return [
    ...(best && !sameSize(best, now)
      ? [
          actionRow(
            'Ajustar o monitor de lá ao meu',
            'monitor',
            change(best),
            `Muda de ${inWords(now)} para ${inWords(best)} até você sair`,
          ),
        ]
      : []),
    ...(original && !sameSize(original, now)
      ? [actionRow('Voltar à resolução de lá', 'undo', change(original), inWords(original))]
      : []),
  ];
}

function confirmRestart(s: Session): HTMLElement {
  const buttons = document.createElement('div');
  buttons.className = 'answers';
  const answer = (label: string, className: string, onTap: () => void) => {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = className;
    button.textContent = label;
    button.onclick = onTap;
    buttons.append(button);
  };
  answer('Cancelar', '', () => {
    asksRestart = false;
    bar.reopen('more');
  });
  answer('Reiniciar agora', 'there', () => {
    bar.close();
    restartedAt = Date.now();
    s.restart();
  });
  return makePanel(
    `Reiniciar ${computer}?`,
    note('O que estiver aberto lá fecha sem salvar. Você entra sozinho quando ele voltar.'),
    buttons,
  );
}

const more = (s: Session) => (asksRestart ? confirmRestart(s) : options(s));

const options = (s: Session) =>
  makePanel(
    'Mais',
    ...hiding(s),
    s.controls
      ? switchRow(
          'Bloquear o sistema ao sair',
          'lock',
          chosen.lockOnExit,
          (on) => {
            s.locksOnExit = chosen.lockOnExit = on;
          },
          'Pede a senha de quem sentar',
        )
      : undefined,
    heading('Outras opções'),
    s.controls
      ? switchRow('Copiar aqui e colar lá', 'copy', chosen.clipboard, (on) => {
          s.sharesClipboard = chosen.clipboard = on;
        })
      : undefined,
    canTalk() && s.permissions.get(PermissionInfo_Permission.Audio) !== false
      ? switchRow('Ouvir o som de lá', 'sound', chosen.hears, (on) => {
          speaker.open();
          chosen.hears = on;
          s.hears = on || call.state === 'talking';
        })
      : undefined,
    actionRow('Foto da tela', 'camera', () => {
      bar.close();
      savePicture(canvas);
    }),
    recording.on
      ? actionRow('Parar de gravar', 'stop', () => {
          bar.close();
          void recording.stop();
        })
      : mayRecord(s)
        ? actionRow(
            'Gravar',
            'video',
            recording.state === 'saving'
              ? undefined
              : () => {
                  bar.close();
                  void recording.start();
                },
            'Um vídeo da tela de lá, salvo neste computador',
          )
        : undefined,
    actionRow('Atualizar a imagem', 'reload', () => {
      bar.close();
      s.refresh();
    }),
    s.controls && s.permissions.get(PermissionInfo_Permission.Restart) === true
      ? actionRow(
          'Reiniciar o computador de lá',
          'power',
          s.viewOnly
            ? undefined
            : () => {
                asksRestart = true;
                bar.reopen('more');
              },
        )
      : undefined,
    about(COMMIT),
  );

/** Todos juntos não é monitor nenhum: o jeito que só serve no 1 avisa. */
const onScreen = (s: Session) => (s.together ? -1 : s.current);

/** O primeiro jeito serve; os outros aparecem para quando ele não funciona naquele computador. */
function hiding(s: Session): HTMLElement[] {
  const rows: HTMLElement[] = [];
  const off = !s.controls || s.viewOnly;
  if (privacy.mayBlock && s.platform === 'Windows') {
    rows.push(
      switchRow(
        'Bloquear mouse e teclado de lá',
        'keyboard',
        privacy.blocked,
        (on) => privacy.block(on),
        'Ninguém mexe junto com você',
        off && !privacy.blocked,
      ),
    );
  }
  const [first, ...others] = privacy.ways;
  if ((!privacy.mayHide && !privacy.hidden) || !first) return rows;
  rows.push(
    switchRow(
      'Esconder a tela de lá',
      'eyeOff',
      privacy.hidden,
      (on) => (on ? privacy.hide(first, onScreen(s)) : privacy.show()),
      privacy.isWaiting ? 'Um instante…' : 'Quem está lá não vê o que você faz',
      privacy.isWaiting || (off && !privacy.hidden),
    ),
  );
  if (privacy.hidden || privacy.isWaiting) return rows;
  for (const [i, way] of others.entries()) {
    rows.push(
      actionRow(
        `Esconder de outro jeito${others.length > 1 ? ` (${i + 1})` : ''}`,
        'eyeOff',
        off ? undefined : () => privacy.hide(way, onScreen(s)),
        'Se o de cima não funcionar neste computador',
      ),
    );
  }
  return rows;
}

function syncPrivacy(s: Session) {
  privacy.ways = s.hidingWays;
  privacy.mayHide = s.permissions.get(PermissionInfo_Permission.PrivacyMode) === true;
  privacy.mayBlock = s.permissions.get(PermissionInfo_Permission.BlockInput) === true;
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
  computer = message.computer;
  find('name').textContent = computer;
  document.title = `${computer} · Ao Lado`;
  files.allow(rights());
  if (message.purpose === 'files') return files.enter(server, message);
  const failure = way.granted(message.backup !== undefined);
  if (failure) return ended(failure);
  mark('granted');
  leaveSession();
  if (message.backup) cover('Entrando pelo caminho de reserva…', waiting.on);
  let shown = false;
  const show = () => {
    if (shown || session !== opened) return;
    shown = true;
    cover();
    canvas.focus();
  };
  const opened = new Session(canvas, {
    onStep: (step) => {
      mark(step);
      const said = SAID[step];
      // Esperando o computador voltar, quem fala é a espera.
      if (said && !waiting.on) cover(said);
    },
    onReady: () => {
      if (waiting.on) {
        waiting.stop();
        tellTitle(`Abriu: ${computer}`);
      }
      retries = 0;
      since ||= Date.now();
      opened.viewOnly = chosen.viewOnly;
      if (chosen.quality !== ImageQuality.Balanced) opened.quality = chosen.quality;
      if (!chosen.clipboard) opened.sharesClipboard = false;
      release = control(
        opened,
        canvas,
        () => chosen.clipboard,
        () => chosen.byLetter,
        () => chosen.rightIsMeta,
      );
      if (opened.showsMarks && capabilities.includes('draw')) {
        const sides = { left: find('left'), right: find('right') };
        drawing = new Drawing(opened, canvas, sides, (active) => {
          paint();
          if (!active) canvas.focus();
        });
      }
      if (chosen.lockOnExit) opened.locksOnExit = true;
      if (chosen.together) opened.watchAll();
      if (chosen.hears) opened.hears = true;
      // A tela aparece com a primeira imagem. Se ela não vier, quem entrou ainda precisa dos botões.
      cover(SAID.identified);
      setTimeout(show, PICTURE_TAKES);
      // As permissões chegam logo depois da entrada, uma por mensagem.
      setTimeout(() => {
        if (session !== opened) return;
        syncPrivacy(opened);
        privacy.restore();
      }, 500);
    },
    onDisplays: paint,
    onControl: () => {
      syncPrivacy(opened);
      if (!mayRecord(opened)) void recording.stop('O outro lado não deixa mais gravar.');
      paint();
    },
    onPrivacy: (answer) => privacy.receive(answer),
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
    onAnswer: (accepted, at) => call.answered(accepted, at),
    onHangUp: () => call.closedThere(),
    onSound: (sound) => {
      if (!canTalk()) return;
      if (sound instanceof Uint8Array) speaker.hear(sound);
      else speaker.tune(sound);
    },
    onEnd: (end) => {
      const shown = end.unreached ? way.missed(end) : end;
      if (shown) ended(shown);
    },
  });
  let pictured = false;
  opened.screen.onPicture = () => {
    if (!pictured) {
      pictured = true;
      mark('picture');
      show();
    }
    recording.touch();
  };
  session = opened;
  void opened.open(server, message, ahead);
  ahead = undefined;
}

function leaveSession() {
  call.lost();
  // Antes de fechar: ainda dá para contar ao outro lado que parou.
  void recording.stop('A gravação parou junto com o acesso.');
  privacy.lost();
  drawing?.close();
  drawing = undefined;
  release?.();
  release = undefined;
  session?.close();
  session = undefined;
}

function ended({ reason, dropped }: End) {
  leaveSession();
  ahead?.close();
  bar.close();
  if (Date.now() - restartedAt < RESTART_TAKES) {
    restartedAt = 0;
    waiting.missed();
    cover(`${computer} está reiniciando`, true);
    return;
  }
  const wait = RETRIES[retries];
  if (dropped && wait !== undefined) {
    retries += 1;
    cover('A conexão caiu. Entrando de novo…');
    setTimeout(() => way.start(), wait);
    return;
  }
  if (isAway(reason)) {
    waiting.missed();
    if (waiting.on) cover(`${computer} está reiniciando ou desligado`, true);
    return;
  }
  waiting.stop();
  // Quem foi tirado de lá sai também dos arquivos.
  files.end();
  privacy.forget();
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
  else {
    ahead?.close();
    const failure = way.refused();
    if (failure) return ended(failure);
    waiting.stop();
    cover(event.data.message, true);
  }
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
  waiting.stop();
  // Quem pediu para sair não precisa ler por que parou.
  void recording.stop();
  leaveSession();
  files.end();
  // O site tira esta página do ar assim que ouve: o arquivo precisa estar pronto antes.
  if (recording.state === 'saving') cover('Salvando a gravação…');
  void recording.stop().then(() => window.parent.postMessage({ type: 'leave' }, location.origin));
}
find('back').onclick = leave;
find('again').onclick = () => {
  if (waiting.on) return waiting.tryNow();
  retries = 0;
  cover('Entrando…');
  way.start();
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
  // Recusado uma vez, o navegador não pergunta mais: sem dizer, o Alt+Tab daqui pareceria defeito.
  if (full) {
    void keyboard?.lock().catch(() => {
      if (document.fullscreenElement) {
        warn('O navegador não deixou levar os atalhos. Libere o teclado no cadeado do endereço.');
      }
    });
  }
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
  if (recording.on) paintRecording();
  if (call.state === 'talking') paintCall();
}, 1_000);
window.addEventListener('beforeunload', (event) => {
  if (recording.isOnlyInMemory) event.preventDefault();
});
window.addEventListener('pagehide', () => {
  leaveSession();
  recording.abandon();
});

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
find('call-icon').append(icon('phone'));
paint();
if (onlyFiles) {
  document.body.classList.add('only-files');
  find('panel').append(about(COMMIT));
  files.show();
} else if (!(await canDecode())) {
  cover('Este navegador não consegue mostrar a tela. Use o Chrome ou o Edge atualizados.', false);
} else way.start();
