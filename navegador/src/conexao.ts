/** Do clique em Entrar até a conversa cifrada com o computador de lá, sempre pelo repasse. */
import { create, fromBinary, type MessageInitShape, toBinary } from '@bufbuild/protobuf';

import { Channel, Silence } from './canal';
import { agree, type Cipher, fromBase64, openIdentity, ready } from './cifra';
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
/** O servidor chama o computador por UDP, e o chamado pode se perder no caminho. */
const CALLS = [4_000, 6_000, 9_000];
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

/** Pede ao servidor que chame o computador para o repasse. */
async function call(
  server: Server,
  engineId: string,
  connType: ConnType,
  timeout: number,
  onStep: OnStep,
) {
  const channel = await Channel.open(server.rendezvous, TIMEOUT);
  onStep('server');
  try {
    onStep('call');
    channel.send(
      encode({
        case: 'punchHoleRequest',
        value: {
          id: engineId,
          // Navegador não abre caminho direto: dizer isto já leva ao repasse.
          natType: NatType.SYMMETRIC,
          forceRelay: true,
          licenceKey: server.key,
          connType,
          version: VERSION,
        },
      }),
    );
    for (;;) {
      const { union } = fromBinary(RendezvousMessageSchema, await channel.next(timeout));
      if (union.case === 'relayResponse') {
        const answer = union.value;
        if (answer.refuseReason) throw new Error(answer.refuseReason);
        if (answer.union.case !== 'pk') throw new Error('O servidor não disse quem é o computador.');
        return { uuid: answer.uuid, identity: answer.union.value };
      }
      if (union.case === 'punchHoleResponse') {
        throw new Error(
          union.value.otherFailure || FAILURE[union.value.failure] || 'O computador não atendeu.',
        );
      }
    }
  } finally {
    channel.close();
  }
}

async function insist(server: Server, engineId: string, connType: ConnType, onStep: OnStep) {
  for (const [i, timeout] of CALLS.entries()) {
    try {
      return await call(server, engineId, connType, timeout, onStep);
    } catch (error) {
      // Recusa é resposta: só o silêncio merece outra tentativa.
      if (!(error instanceof Silence) || i === CALLS.length - 1) throw error;
    }
  }
  throw new Silence();
}

/** Pelo servidor de encontro, que chama o computador e assina a chave dele. */
async function called(server: Server, engineId: string, connType: ConnType, onStep: OnStep) {
  const { uuid, identity } = await insist(server, engineId, connType, onStep);
  onStep('answered');
  return { uuid, signKey: openIdentity(identity, fromBase64(server.key), engineId).pk };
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
  onStep: OnStep = () => {},
): Promise<Link> {
  await ready();
  const { uuid, signKey } = backup
    ? // Quem garante a chave aqui é a API, que a ouviu do próprio computador. O repasse não a escolhe.
      { uuid: backup.code, signKey: fromBase64(backup.identity) }
    : await called(server, engineId, connType, onStep);
  const channel = await Channel.open(server.relay, TIMEOUT);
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
}
