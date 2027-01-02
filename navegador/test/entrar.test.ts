import { create, fromBinary, type MessageInitShape, toBinary } from '@bufbuild/protobuf';
import sodium from 'libsodium-wrappers';
import { afterEach, beforeAll, beforeEach, expect, it, vi } from 'vitest';

import { encodeIdentity, ready } from '../src/cifra';
import { Ahead, connect } from '../src/conexao';
import { MessageSchema } from '../src/gerado/message_pb';
import { IdPkSchema, RendezvousMessageSchema } from '../src/gerado/rendezvous_pb';

const ID = '123';
type Socket = { url: string; sent: Uint8Array[]; closed: boolean; reply: (data: Uint8Array) => void };
let sockets: Socket[];
/** O que o servidor de encontro faz com cada pedido, contado desde o primeiro. */
let onCall: (nth: number) => Uint8Array | undefined;
let server: { rendezvous: string; relay: string; key: string };
let serverKey: Uint8Array;
let computer: { publicKey: Uint8Array; privateKey: Uint8Array };

beforeAll(ready);
beforeEach(() => {
  vi.useFakeTimers();
  sockets = [];
  const pair = sodium.crypto_sign_keypair();
  serverKey = pair.privateKey;
  computer = sodium.crypto_sign_keypair();
  const key = sodium.to_base64(pair.publicKey, sodium.base64_variants.ORIGINAL);
  server = { rendezvous: 'ws://x/ws/id', relay: 'ws://x/ws/relay', key };
  let calls = 0;
  vi.stubGlobal(
    'WebSocket',
    class {
      static OPEN = 1;
      readyState = 0;
      onopen?: () => void;
      onmessage?: (event: { data: ArrayBuffer }) => void;
      me: Socket;
      constructor(url: string) {
        const reply = (data: Uint8Array) =>
          setTimeout(() => this.onmessage?.({ data: new Uint8Array(data).buffer }), 10);
        this.me = { url, sent: [], closed: false, reply };
        sockets.push(this.me);
        setTimeout(() => {
          this.readyState = 1;
          this.onopen?.();
        }, 10);
      }
      send(data: Uint8Array) {
        this.me.sent.push(data);
        if (this.me.url === server.rendezvous) {
          const answer = onCall(calls++);
          if (answer) this.me.reply(answer);
        } else if (this.me.sent.length === 1) this.me.reply(introduction());
      }
      close() {
        this.me.closed = true;
        this.readyState = 3;
      }
    },
  );
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const signed = (id: string, pk: Uint8Array, by: Uint8Array) =>
  sodium.crypto_sign(encodeIdentity(create(IdPkSchema, { id, pk, kxVersion: 1 })), by);
const introduction = () =>
  toBinary(
    MessageSchema,
    create(MessageSchema, {
      union: {
        case: 'signedId',
        value: { id: signed(ID, sodium.crypto_box_keypair().publicKey, computer.privateKey) },
      },
    }),
  );
const answer = (id = ID, by = serverKey) => {
  const union: MessageInitShape<typeof RendezvousMessageSchema>['union'] = {
    case: 'relayResponse',
    value: { uuid: 'u', union: { case: 'pk', value: signed(id, computer.publicKey, by) } },
  };
  return toBinary(RendezvousMessageSchema, create(RendezvousMessageSchema, { union }));
};
const of = (url: string) => sockets.filter((s) => s.url === url);

it('procura o servidor antes do passe, sem chamar o computador', async () => {
  onCall = () => answer();
  const ahead = new Ahead(server);
  await vi.advanceTimersByTimeAsync(500);
  expect(sockets.map((s) => s.url)).toEqual([server.rendezvous, server.relay]);
  expect(sockets.flatMap((s) => s.sent)).toEqual([]);

  const steps: string[] = [];
  const entering = connect(server, ID, undefined, undefined, ahead, (s) => steps.push(s));
  await vi.advanceTimersByTimeAsync(100);
  await entering;
  expect(sockets).toHaveLength(2);
  expect(steps).toEqual(['server', 'call', 'answered', 'relay', 'identified']);
  // A do encontro já serviu; a do repasse é a conversa.
  expect(sockets.map((s) => s.closed)).toEqual([true, false]);
});

it('recusado o passe, fecha o que tinha aberto', async () => {
  const ahead = new Ahead(server);
  ahead.close();
  await vi.advanceTimersByTimeAsync(100);
  expect(sockets.map((s) => s.closed)).toEqual([true, true]);
});

it('chamado que se perdeu se repete em menos de um segundo, na mesma conexão', async () => {
  onCall = (nth) => (nth === 0 ? undefined : answer());
  const entering = connect(server, ID);
  await vi.advanceTimersByTimeAsync(1_000);
  await entering;
  expect(of(server.rendezvous)).toHaveLength(1);
  expect(of(server.rendezvous)[0]?.sent).toHaveLength(2);
  // Atendido, não chama mais.
  await vi.advanceTimersByTimeAsync(20_000);
  expect(of(server.rendezvous)[0]?.sent).toHaveLength(2);
});

it('a resposta do vizinho de endereço não serve: chama de novo', async () => {
  onCall = (nth) => answer(nth === 0 ? '999' : ID);
  const entering = connect(server, ID);
  await vi.advanceTimersByTimeAsync(200);
  await entering;
  expect(of(server.rendezvous)).toHaveLength(2);
});

it('identidade que o servidor não assinou encerra, sem ir ao repasse', async () => {
  onCall = () => answer(ID, sodium.crypto_sign_keypair().privateKey);
  const entering = expect(connect(server, ID)).rejects.toThrow();
  await vi.advanceTimersByTimeAsync(200);
  await entering;
  expect(of(server.rendezvous)).toHaveLength(1);
  expect(of(server.relay)).toMatchObject([{ sent: [], closed: true }]);
});

it('computador que nunca atende: desiste nos mesmos 19 s', async () => {
  onCall = () => undefined;
  const entering = expect(connect(server, ID)).rejects.toThrow('O computador não respondeu.');
  await vi.advanceTimersByTimeAsync(19_100);
  await entering;
  expect(of(server.rendezvous)).toHaveLength(3);
});
