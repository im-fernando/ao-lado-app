import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import sodium from 'libsodium-wrappers';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { encodeIdentity, ready } from '../src/cifra';
import { connect } from '../src/conexao';
import { MessageSchema } from '../src/gerado/message_pb';
import { IdPkSchema, RendezvousMessageSchema } from '../src/gerado/rendezvous_pb';
import { SecondTry } from '../src/reserva';

describe('segunda tentativa', () => {
  const make = () => {
    const ask = vi.fn();
    return { ask, way: new SecondTry<string>(ask) };
  };

  it('tenta o normal primeiro, e a reserva uma vez', () => {
    const { ask, way } = make();
    way.start();
    expect(way.granted(false)).toBeUndefined();
    expect(way.missed('desligado')).toBeUndefined();
    expect(way.granted(true)).toBeUndefined();
    // A reserva também não chegou: fica a primeira falha.
    expect(way.missed('sem resposta')).toBe('desligado');
    expect(ask.mock.calls).toEqual([[false], [true]]);
    way.start();
    expect(way.missed('desligado')).toBeUndefined();
  });

  it('recusa e site antigo mostram a falha de sempre', () => {
    const { way } = make();
    way.start();
    expect(way.refused()).toBeUndefined();
    way.missed('desligado');
    expect(way.refused()).toBe('desligado');
    way.missed('desligado');
    expect(way.granted(false)).toBe('desligado');
  });
});

describe('encontro no repasse', () => {
  const ID = '123';
  let sign: { publicKey: Uint8Array; privateKey: Uint8Array };
  const opened: string[] = [];
  const sent: Uint8Array[] = [];
  /** Com que chave o outro lado assina. */
  let signer: Uint8Array;

  beforeAll(ready);
  beforeEach(() => {
    sign = sodium.crypto_sign_keypair();
    signer = sign.privateKey;
    opened.length = sent.length = 0;
    vi.stubGlobal(
      'WebSocket',
      class {
        static OPEN = 1;
        readyState = 1;
        onopen?: () => void;
        onmessage?: (event: { data: ArrayBuffer }) => void;
        constructor(url: string) {
          opened.push(url);
          setTimeout(() => this.onopen?.());
        }
        send(data: Uint8Array) {
          sent.push(data);
          if (sent.length > 1) return;
          const pk = sodium.crypto_box_keypair().publicKey;
          const identity = encodeIdentity(create(IdPkSchema, { id: ID, pk, kxVersion: 1 }));
          const message = create(MessageSchema, {
            union: { case: 'signedId', value: { id: sodium.crypto_sign(identity, signer) } },
          });
          const bytes = toBinary(MessageSchema, message);
          setTimeout(() => this.onmessage?.({ data: new Uint8Array(bytes).buffer }));
        }
        close() {}
      },
    );
  });
  afterEach(() => vi.unstubAllGlobals());

  const server = { rendezvous: 'ws://x/ws/id', relay: 'ws://x/ws/relay', key: '' };
  const enter = () =>
    connect(server, ID, undefined, {
      code: 'encontro',
      identity: sodium.to_base64(sign.publicKey, sodium.base64_variants.ORIGINAL),
    });

  it('vai direto ao repasse com o código, sem passar pelo servidor de encontro', async () => {
    await enter();
    expect(opened).toEqual(['ws://x/ws/relay']);
    const { union } = fromBinary(RendezvousMessageSchema, sent[0]!);
    expect(union).toMatchObject({ case: 'requestRelay', value: { uuid: 'encontro' } });
    expect(sent).toHaveLength(2);
  });

  it('quem não tem a chave do computador não passa por ele, e não recebe nada', async () => {
    signer = sodium.crypto_sign_keypair().privateKey;
    await expect(enter()).rejects.toThrow();
    expect(sent).toHaveLength(1);
  });
});
