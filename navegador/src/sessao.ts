import { create, type MessageInitShape } from '@bufbuild/protobuf';

import { type Ahead, type Backup, connect, type Link, type Server, VERSION } from './conexao';
import {
  type AudioFormat,
  AudioFormatSchema,
  type BackNotification,
  CaptureDisplaysSchema,
  ChatMessageSchema,
  type Clipboard,
  ClipboardFormat,
  ControlKey,
  type CursorData,
  type DisplayInfo,
  DisplayResolutionSchema,
  ImageQuality,
  KeyboardMode,
  type Message,
  type Misc,
  OptionMessage_BoolOption,
  OptionMessageSchema,
  PermissionInfo_Permission,
  PluginRequestSchema,
  SupportedDecoding_PreferCodec,
  TogglePrivacyModeSchema,
} from './gerado/message_pb';
import { MARKS_CHANNEL, MARKS_SUPPORT } from './marcas';
import { hidingWays } from './privacidade';
import type { Size } from './resolucao';
import { position } from './teclas';
import type { Step } from './tempos';
import { copiedText } from './texto';
import { type Area, around, Screen } from './video';

export type Entry = { engineId: string; ticket: string; person: string; backup?: Backup };
export type End = {
  reason: string;
  /** Caiu sozinho: vale tentar de novo sem perguntar. */
  dropped: boolean;
  /** Nem chegou a falar com o computador. */
  unreached?: boolean;
};
export type SessionEvents = {
  onStep: (step: Step) => void;
  onReady: () => void;
  onDisplays: () => void;
  onControl: () => void;
  onPrivacy: (answer: BackNotification) => void;
  onCursor: (cursor: CursorData | string) => void;
  onCopied: (text: string) => void;
  onChat: (text: string) => void;
  /** Atenderam ou não. */
  onAnswer: (accepted: boolean, at: bigint) => void;
  /** Desligaram a chamada de lá. */
  onHangUp: () => void;
  onSound: (format: AudioFormat | Uint8Array) => void;
  onEnd: (end: End) => void;
};

/** De lá chega uma medida por segundo. Silêncio deste tamanho é rede morta que não avisou. */
const SILENCE = 12_000;

/** Um acesso aberto. Terminou, terminou: entrar de novo é outro. */
export class Session {
  private link?: Link;
  private ended = false;
  private ready = false;
  private heardAt = 0;
  private watchdog = 0;
  displays: DisplayInfo[] = [];
  current = 0;
  /** Todos os monitores na mesma imagem. */
  together = false;
  platform = '';
  /** O app de lá sabe mostrar marcas. */
  showsMarks = false;
  /** O papel deixa mexer, e quem está lá não desligou. */
  controls = true;
  /** A pessoa daqui escolheu só olhar. */
  viewOnly = false;
  /** O que o passe deixa e ninguém de lá desligou. */
  readonly permissions = new Map<PermissionInfo_Permission, boolean>();
  /** As resoluções que cada monitor de lá aceita. Chegam junto com ele, ao entrar ou trocar. */
  private readonly resolutions = new Map<number, Size[]>();
  /** Os jeitos de esconder a tela que aquele computador aceita. */
  hidingWays: string[] = [];
  readonly screen: Screen;
  /** Ida e volta até lá, em ms, medida pelo outro lado. */
  delay = 0;

  constructor(
    canvas: HTMLCanvasElement,
    private readonly events: SessionEvents,
  ) {
    this.screen = new Screen(canvas, () => this.misc({ case: 'refreshVideo', value: true }));
  }

  async open(server: Server, entry: Entry, ahead?: Ahead) {
    try {
      const link = await connect(server, entry.engineId, undefined, entry.backup, ahead, (step) => {
        if (!this.ended) this.events.onStep(step);
      });
      // Fecharam a página enquanto conectava.
      if (this.ended) return link.close();
      this.link = link;
      this.heardAt = performance.now();
      this.watchdog = window.setInterval(() => {
        if (performance.now() - this.heardAt > SILENCE) this.end('A conexão caiu.', true);
      }, 2_000);
      link.listen(
        (message) => {
          this.heardAt = performance.now();
          this.receive(message, entry);
        },
        () => this.end('A conexão caiu.', true),
      );
    } catch (error) {
      this.end((error as Error).message, false, true);
    }
  }

  private receive({ union }: Message, entry: Entry) {
    switch (union.case) {
      case 'hash':
        return this.login(entry);
      case 'loginResponse': {
        const answer = union.value.union;
        if (answer.case === 'error') return this.end(answer.value, false);
        if (answer.case !== 'peerInfo') return;
        this.ready = true;
        this.events.onStep('inside');
        this.platform = answer.value.platform;
        this.hidingWays = hidingWays(answer.value.platformAdditions);
        this.showsMarks = supports(answer.value.platformAdditions, MARKS_SUPPORT);
        this.displays = answer.value.displays;
        this.current = answer.value.currentDisplay;
        this.resolutions.set(this.current, answer.value.resolutions?.resolutions ?? []);
        return this.events.onReady();
      }
      case 'peerInfo':
        // Ligaram, tiraram ou mudaram um monitor.
        if (union.value.displays.length === 0) return;
        this.displays = union.value.displays;
        if (this.together) this.watchAll();
        else if (this.current >= this.displays.length) this.watch(0);
        return this.events.onDisplays();
      case 'videoFrame':
        // Ao trocar, ainda chega um resto do monitor de antes.
        if (this.together || union.value.display === this.current) this.screen.show(union.value);
        return;
      case 'cursorData':
        return this.events.onCursor(union.value);
      case 'cursorId':
        return this.events.onCursor(union.value);
      case 'clipboard':
        return this.copied([union.value]);
      case 'multiClipboards':
        return this.copied(union.value.clipboards);
      case 'testDelay':
        if (union.value.fromClient) return;
        // Zero é a primeira pergunta, antes de haver resposta para medir.
        this.delay = union.value.lastDelay || this.delay;
        return this.link?.send(union);
      case 'voiceCallResponse':
        return this.events.onAnswer(union.value.accepted, union.value.reqTimestamp);
      case 'voiceCallRequest':
        if (!union.value.isConnect) this.events.onHangUp();
        return;
      case 'audioFrame':
        return this.events.onSound(union.value.data);
      case 'misc':
        return this.told(union.value.union);
    }
  }

  private told(union: Misc['union']) {
    if (union.case === 'closeReason') return this.end(union.value, false);
    if (union.case === 'audioFormat') return this.events.onSound(union.value);
    if (union.case === 'chatMessage') return this.events.onChat(union.value.text);
    if (union.case === 'backNotification') return this.events.onPrivacy(union.value);
    if (union.case === 'permissionInfo') {
      const { permission, enabled } = union.value;
      this.permissions.set(permission, enabled);
      if (permission === PermissionInfo_Permission.Keyboard) this.controls = enabled;
      return this.events.onControl();
    }
    if (union.case === 'switchDisplay') {
      const { display, x, y, width, height, resolutions, originalResolution } = union.value;
      if (resolutions?.resolutions.length) this.resolutions.set(display, resolutions.resolutions);
      const known = this.displays[display];
      if (known && width > 0) {
        const { x: left, y: top, width: wide, height: high } = known;
        Object.assign(known, { x, y, width, height });
        if (originalResolution) known.originalResolution = originalResolution;
        const moved = left !== x || top !== y || wide !== width || high !== height;
        if (this.together && moved) this.watchAll();
      }
      this.events.onDisplays();
    }
  }

  private copied(clipboards: Clipboard[]) {
    const text = copiedText(clipboards);
    if (text) this.events.onCopied(text);
  }

  private login(entry: Entry) {
    this.link?.send({
      case: 'loginRequest',
      value: {
        username: entry.engineId,
        myId: 'navegador',
        myName: entry.person,
        myPlatform: 'Web',
        version: VERSION,
        aoLadoTicket: entry.ticket,
        // Sem esperar aviso de cada quadro, que custaria uma ida e volta por imagem: quem segura o
        // ritmo é o outro lado, pelo atraso que ele mede no `testDelay`.
        videoAckRequired: false,
        option: {
          imageQuality: ImageQuality.Balanced,
          disableAudio: OptionMessage_BoolOption.Yes,
          supportedDecoding: { abilityVp9: 1, prefer: SupportedDecoding_PreferCodec.VP9 },
        },
      },
    });
  }

  private misc(union: Misc['union']) {
    this.link?.send({ case: 'misc', value: { union } });
  }

  /** A parte da mesa de lá que está na tela daqui: um monitor, ou a volta de todos. */
  get display(): Area | undefined {
    return this.together ? around(this.displays) : this.displays[this.current];
  }

  /** Todos juntos, cada um no lugar que tem na mesa. Com um só, não há o que juntar. */
  watchAll() {
    if (this.displays.length < 2) return this.watch(0);
    this.together = true;
    this.screen.arrange(this.displays);
    this.misc({
      case: 'captureDisplays',
      value: create(CaptureDisplaysSchema, { set: this.displays.map((_, i) => i) }),
    });
    // O que já vinha não recomeça sozinho, e tela parada não manda quadro novo.
    this.refresh();
    this.events.onDisplays();
  }

  watch(display: number) {
    this.current = display;
    const wasTogether = this.together;
    this.together = false;
    this.screen.arrange();
    this.link?.send({
      case: 'misc',
      value: { union: { case: 'switchDisplay', value: { display } } },
    });
    this.link?.send({
      case: 'misc',
      value: { union: { case: 'captureDisplays', value: { set: [display] } } },
    });
    // Este já vinha junto com os outros: sem pedir, só viria o que mudasse.
    if (wasTogether) this.refresh();
    this.events.onDisplays();
  }

  /** O monitor que se vê, com o que ele aceita. Juntos, não há um só para mudar. */
  get monitor(): { now: Size; original?: Size; available: Size[] } | undefined {
    const now = this.displays[this.current];
    if (this.together || !now) return undefined;
    const original = now.originalResolution;
    return {
      now,
      ...(original && original.width > 0 && { original }),
      available: this.resolutions.get(this.current) ?? [],
    };
  }

  /** O programa de lá volta ao que era quando o acesso termina. */
  resize({ width, height }: Size) {
    if (!this.acts) return;
    this.misc({
      case: 'changeDisplayResolution',
      value: create(DisplayResolutionSchema, {
        display: this.current,
        resolution: { width, height },
      }),
    });
  }

  /** Na hora, sem esperar nenhum programa de lá. */
  restart() {
    if (this.acts) this.misc({ case: 'restartRemoteDevice', value: true });
  }

  private get acts() {
    return this.controls && !this.viewOnly;
  }

  mouse(mask: number, x: number, y: number) {
    if (this.acts) this.link?.send({ case: 'mouseEvent', value: { mask, x, y } });
  }

  /** As travas vão junto: sem elas o outro lado desligaria o Caps Lock dele para acompanhar. */
  key(position: number, down: boolean, locks: ControlKey[]) {
    if (!this.acts) return;
    this.link?.send({
      case: 'keyEvent',
      value: {
        down,
        mode: KeyboardMode.Map,
        union: { case: 'chr', value: position },
        modifiers: locks,
      },
    });
  }

  /** Aperta todas, na ordem, e solta de trás para a frente. */
  chord(codes: string[], locks: ControlKey[]) {
    const keys = codes.map((code) => position(code, this.platform)).filter((k) => k !== undefined);
    for (const key of keys) this.key(key, true, locks);
    for (const key of keys.reverse()) this.key(key, false, locks);
  }

  /** Teclas que o navegador nunca entregaria. */
  press(key: ControlKey.CtrlAltDel | ControlKey.LockScreen) {
    if (!this.acts) return;
    this.link?.send({
      case: 'keyEvent',
      value: {
        down: true,
        mode: KeyboardMode.Legacy,
        union: { case: 'controlKey', value: key },
      },
    });
  }

  /** O texto que a tecla fez aqui, seja qual for o teclado de lá. */
  write(text: string, locks: ControlKey[]) {
    if (!this.acts) return;
    this.link?.send({
      case: 'keyEvent',
      value: {
        down: true,
        // Letra por letra, o outro lado cortaria um emoji ao meio neste modo.
        mode: /[\u{10000}-\u{10ffff}]/u.test(text) ? KeyboardMode.Legacy : KeyboardMode.Translate,
        union: { case: 'seq', value: text },
        // No Windows a trava não muda a letra: dizer a daqui evita que ele a ligue e desligue a cada uma.
        modifiers: this.platform === 'Windows' ? locks : [],
      },
    });
  }

  /** Para o campo que não aceita colar: escreve letra por letra lá. */
  type(text: string) {
    if (!this.acts) return;
    this.link?.send({
      case: 'keyEvent',
      value: { press: true, mode: KeyboardMode.Legacy, union: { case: 'seq', value: text } },
    });
  }

  say(text: string) {
    this.misc({ case: 'chatMessage', value: create(ChatMessageSchema, { text }) });
  }

  /** Sem ser pedido, o som gastaria a internet do posto à toa. */
  set hears(on: boolean) {
    this.option({ disableAudio: on ? OptionMessage_BoolOption.No : OptionMessage_BoolOption.Yes });
  }

  /** Chama, ou desliga. */
  call(isConnect: boolean, reqTimestamp = BigInt(Date.now())) {
    this.link?.send({ case: 'voiceCallRequest', value: { isConnect, reqTimestamp } });
  }

  startVoice() {
    this.misc({
      case: 'audioFormat',
      value: create(AudioFormatSchema, { sampleRate: 48_000, channels: 1 }),
    });
  }

  voice(data: Uint8Array) {
    this.link?.send({ case: 'audioFrame', value: { data } });
  }

  set quality(imageQuality: ImageQuality) {
    this.option({ imageQuality });
  }

  set sharesClipboard(on: boolean) {
    this.option({
      disableClipboard: on ? OptionMessage_BoolOption.No : OptionMessage_BoolOption.Yes,
    });
  }

  hide(way: string, on: boolean) {
    this.misc({
      case: 'togglePrivacyMode',
      value: create(TogglePrivacyModeSchema, { implKey: way, on }),
    });
  }

  set blocksInput(on: boolean) {
    this.option({ blockInput: on ? OptionMessage_BoolOption.Yes : OptionMessage_BoolOption.No });
  }

  set locksOnExit(on: boolean) {
    this.option({
      lockAfterSessionEnd: on ? OptionMessage_BoolOption.Yes : OptionMessage_BoolOption.No,
    });
  }

  /** Está gravando: o outro lado fica sabendo, como acontece com o app. */
  set records(on: boolean) {
    this.misc({ case: 'clientRecordStatus', value: on });
  }

  private option(value: MessageInitShape<typeof OptionMessageSchema>) {
    this.misc({ case: 'option', value: create(OptionMessageSchema, value) });
  }

  refresh() {
    this.misc({ case: 'refreshVideo', value: true });
  }

  mark(order: string) {
    this.misc({
      case: 'pluginRequest',
      value: create(PluginRequestSchema, {
        id: MARKS_CHANNEL,
        content: new TextEncoder().encode(order),
      }),
    });
  }

  copy(text: string) {
    const clipboard = { format: ClipboardFormat.Text, content: new TextEncoder().encode(text) };
    this.link?.send({ case: 'multiClipboards', value: { clipboards: [clipboard] } });
  }

  private end(reason: string, dropped: boolean, unreached = false) {
    if (this.ended) return;
    const wasReady = this.ready;
    this.close();
    this.events.onEnd({ reason, dropped: dropped && wasReady, unreached });
  }

  close() {
    this.ended = true;
    clearInterval(this.watchdog);
    this.link?.close();
    this.screen.close();
  }
}

/** O que o app de lá anuncia a mais vem num JSON. */
function supports(additions: string, what: string): boolean {
  try {
    return JSON.parse(additions)[what] === true;
  } catch {
    return false;
  }
}
