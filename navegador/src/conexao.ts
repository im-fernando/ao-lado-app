/** Do clique em Entrar até a conversa cifrada com o computador de lá, sempre pelo repasse. */
import { create, fromBinary, type MessageInitShape, toBinary } from '@bufbuild/protobuf';

import { Channel, Silence } from './canal';
import { agree, type Cipher, fromBase64, openIdentity, OtherComputer, ready } from './cifra';
import { type Message, MessageSchema } from './gerado/message_pb';
import {
  ConnType,
  NatType,
  PunchHoleResponse_Failure,
  RendezvousMessageSchema,
} from './gerado/rendezvous_pb';
import { AWAY } from './motivo';
import type { Step } from './tempos';

/** O encontro marcado no repasse quando a rede de lá não deixa o servidor chamar o computador. */
export type Backup = { /** Vale uma vez. */ code: string; /** A chave com que o computador assina quem é. */ identity: string };
export type Server = { rendezvous: string; relay: string; key: string };

type OnStep = (step: Step) => void;

const TIMEOUT = 18_000;
/** O computador de lá busca a ordem a cada 5 s. */
const BACKUP_TIMEOUT = 25_000;
/**
 * O servidor chama o computador por UDP, uma vez por pedido, e o chamado pode se perder no caminho. Dentro de
 * cada tentativa o pedido se repete; a tentativa seguinte usa outra conexão, porque a resposta também se perde.
 * O computador costuma atender em menos de meio segundo.
 */
const CALLS = [
  { asks: [0, 600, 1_500, 2_700], wait: 4_000 },
  { asks: [0, 1_200, 2_600, 4_200], wait: 6_000 },
  { asks: [0, 3_000, 6_000], wait: 9_000 },
];
/** A do motor de que o app parte. O servidor recusa quem não diz a sua. */
export const VERSION = '1.5.5';

type Rendezvous = MessageInitShape<typeof RendezvousMessageSchema>['union'];
const encode = (union: Rendezvous) =>
  toBinary(RendezvousMessageSchema, create(RendezvousMessageSchema, { union }));

const FAILURE: Record<number, string> = {
  [PunchHoleResponse_Failure.ID_NOT_EXIST]: 'Este computador não está conectado ao servidor.',
  [PunchHoleResponse_Failure.OFFLINE]: AWAY,
  [PunchHoleResponse_Failure.LICENSE_MISMATCH]: 'O servidor recusou a chave.',
};

/**
 * As conexões com o servidor, que se abrem juntas e antes de o passe chegar. Até alguém usar, são só portas
 * abertas no servidor: o computador de lá não fica sabendo.
 */
export class Ahead {
  private readonly doors = new Map<keyof Omit<Server, 'key'>, Promise<Channel | undefined>>();

  constructor(
    private readonly server: Server,
    /** O caminho de reserva não passa pelo servidor de encontro. */
    backup = false,
  ) {
    for (const door of backup ? (['relay'] as const) : (['rendezvous', 'relay'] as const)) {
      this.doors.set(
        door,
        Channel.open(server[door], TIMEOUT).catch(() => undefined),
      );
    }
  }

  /** O servidor fecha o que fica parado por 30 s: aí abre outra. */
  async take(door: keyof Omit<Server, 'key'>): Promise<Channel> {
    const early = await this.doors.get(door);
    this.doors.delete(door);
    return early?.isOpen ? early : Channel.open(this.server[door], TIMEOUT);
  }

  /** O que ninguém usou. */
  close() {
    for (const door of this.doors.values()) void door.then((channel) => channel?.close());
    this.doors.clear();
  }
}

/** Pede ao servidor que chame o computador para o repasse. */
async function call(
  ahead: Ahead,
  { key }: Server,
  engineId: string,
  connType: ConnType,
  { asks, wait }: (typeof CALLS)[number],
  onStep: OnStep,
) {
  const channel = await ahead.take('rendezvous');
  onStep('server');
  const request = encode({
    case: 'punchHoleRequest',
    value: {
      id: engineId,
      // Navegador não abre caminho direto: dizer isto já leva ao repasse.
      natType: NatType.SYMMETRIC,
      forceRelay: true,
      licenceKey: key,
      connType,
      version: VERSION,
    },
  });
  const timers = asks.map((at) =>
    setTimeout(() => {
      onStep('call');
      channel.send(request);
    }, at),
  );
  try {
    for (;;) {
      const { union } = fromBinary(RendezvousMessageSchema, await channel.next(wait));
      if (union.case === 'relayResponse') {
        const answer = union.value;
        if (answer.refuseReason) throw new Error(answer.refuseReason);
        if (answer.union.case !== 'pk') throw new Error('O servidor não disse quem é o computador.');
        const signKey = openIdentity(answer.union.value, fromBase64(key), engineId).pk;
        return { uuid: answer.uuid, signKey };
      }
      if (union.case === 'punchHoleResponse') {
        throw new Error(
          union.value.otherFailure || FAILURE[union.value.failure] || 'O computador não atendeu.',
        );
      }
    }
  } finally {
    timers.forEach(clearTimeout);
    channel.close();
  }
}

/** Pelo servidor de encontro, que chama o computador e assina a chave dele. */
async function called(
  ahead: Ahead,
  server: Server,
  engineId: string,
  connType: ConnType,
  onStep: OnStep,
) {
  for (const [i, turn] of CALLS.entries()) {
    try {
      return await call(ahead, server, engineId, connType, turn, onStep);
    } catch (error) {
      // Recusa é resposta: só o silêncio merece outra tentativa. Para o servidor, quem sai pelo mesmo endereço
      // é um só, e às vezes chega aqui a resposta que era do vizinho.
      const again = error instanceof Silence || error instanceof OtherComputer;
      if (!again || i === CALLS.length - 1) throw error;
    }
  }
  throw new Silence();
}

export class Link {
  constructor(
    private readonly channel: Channel,
    private readonly cipher: Cipher,
  ) {}

  send(union: MessageInitShape<typeof MessageSchema>['union']) {
    const data = toBinary(MessageSchema, create(MessageSchema, { union }));
    this.channel.send(this.cipher.seal(data));
  }

  listen(onMessage: (message: Message) => void, onClose: () => void) {
    this.channel.onClose = onClose;
    this.channel.listen((data) => onMessage(fromBinary(MessageSchema, this.cipher.open(data))));
  }

  close() {
    this.channel.close();
  }
}

export async function connect(
  server: Server,
  engineId: string,
  connType = ConnType.DEFAULT_CONN,
  backup?: Backup,
  ahead = new Ahead(server, backup !== undefined),
  onStep: OnStep = () => {},
): Promise<Link> {
  try {
    await ready();
    const { uuid, signKey } = backup
      ? // Quem garante a chave aqui é a API, que a ouviu do próprio computador. O repasse não a escolhe.
        { uuid: backup.code, signKey: fromBase64(backup.identity) }
      : await called(ahead, server, engineId, connType, onStep);
    if (!backup) onStep('answered');
    const channel = await ahead.take('relay');
    onStep('relay');
    try {
      channel.send(
        encode({
          case: 'requestRelay',
          value: { id: engineId, uuid, licenceKey: server.key, connType },
        }),
      );
      const { union } = fromBinary(MessageSchema, await channel.next(backup ? BACKUP_TIMEOUT : TIMEOUT));
      if (union.case !== 'signedId') throw new Error('O computador não se identificou.');
      const { answer, cipher } = agree(openIdentity(union.value.id, signKey, engineId));
      onStep('identified');
      channel.send(
        toBinary(
          MessageSchema,
          create(MessageSchema, { union: { case: 'publicKey', value: answer } }),
        ),
      );
      return new Link(channel, cipher);
    } catch (error) {
      channel.close();
      throw error;
    }
  } finally {
    ahead.close();
  }
}
