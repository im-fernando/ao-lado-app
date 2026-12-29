import type { Link } from './conexao';
import { connect, type Server, VERSION } from './conexao';
import {
  ImageQuality,
  KeyboardMode,
  type Message,
  type PeerInfo,
  SupportedDecoding_PreferCodec,
} from './gerado/message_pb';
import { Screen } from './video';

export type Entry = { engineId: string; ticket: string; person: string };
export type SessionEvents = {
  onReady: (peer: PeerInfo) => void;
  onEnd: (reason: string) => void;
};

/** Um acesso aberto. */
export class Session {
  private link?: Link;
  private ended = false;
  peer?: PeerInfo;
  readonly screen: Screen;
  /** Ida e volta até lá, medida pelo outro lado. */
  delay = 0;

  constructor(
    canvas: HTMLCanvasElement,
    private readonly events: SessionEvents,
  ) {
    this.screen = new Screen(canvas, {
      onBroken: () => this.misc({ case: 'refreshVideo', value: true }),
    });
  }

  async open(server: Server, entry: Entry) {
    const link = await connect(server, entry.engineId);
    // Fecharam a página enquanto conectava.
    if (this.ended) return link.close();
    this.link = link;
    link.listen(
      (message) => this.receive(message, entry),
      () => this.end('A conexão caiu.'),
    );
  }

  private receive({ union }: Message, entry: Entry) {
    switch (union.case) {
      case 'hash':
        return this.login(entry);
      case 'loginResponse': {
        const answer = union.value.union;
        if (answer.case === 'peerInfo') {
          this.peer = answer.value;
          this.events.onReady(answer.value);
        } else if (answer.case === 'error') this.end(answer.value);
        return;
      }
      case 'videoFrame':
        return this.screen.show(union.value);
      case 'testDelay':
        if (union.value.fromClient) return;
        this.delay = union.value.lastDelay;
        return this.link?.send(union);
      case 'misc':
        if (union.value.union.case === 'closeReason') this.end(union.value.union.value);
        return;
    }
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
          supportedDecoding: {
            abilityVp9: 1,
            prefer: SupportedDecoding_PreferCodec.VP9,
          },
        },
      },
    });
  }

  private misc(union: Extract<Message['union'], { case: 'misc' }>['value']['union']) {
    this.link?.send({ case: 'misc', value: { union } });
  }

  mouse(mask: number, x: number, y: number) {
    this.link?.send({ case: 'mouseEvent', value: { mask, x, y } });
  }

  key(position: number, down: boolean) {
    this.link?.send({
      case: 'keyEvent',
      value: { down, mode: KeyboardMode.Map, union: { case: 'chr', value: position } },
    });
  }

  private end(reason: string) {
    if (this.ended) return;
    this.close();
    this.events.onEnd(reason);
  }

  close() {
    this.ended = true;
    this.link?.close();
    this.screen.close();
  }
}
