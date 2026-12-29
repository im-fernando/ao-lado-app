import { create } from '@bufbuild/protobuf';
import sodium from 'libsodium-wrappers';
import { beforeAll, describe, expect, it } from 'vitest';

import { agree, Cipher, encodeIdentity, openIdentity, ready, subkey } from '../src/cifra';
import { IdPkSchema } from '../src/gerado/rendezvous_pb';

beforeAll(ready);

const identity = (id: string, pk: Uint8Array, kxVersion = 1) =>
  create(IdPkSchema, { id, pk, kxVersion });

describe('identidade', () => {
  it('só passa assinada por quem deve, e do computador pedido', () => {
    const signer = sodium.crypto_sign_keypair();
    const other = sodium.crypto_sign_keypair();
    const pk = new Uint8Array(32).fill(7);
    const signed = sodium.crypto_sign(encodeIdentity(identity('123', pk)), signer.privateKey);
    expect(openIdentity(signed, signer.publicKey, '123').pk).toEqual(pk);
    expect(() => openIdentity(signed, other.publicKey, '123')).toThrow();
    expect(() => openIdentity(signed, signer.publicKey, '999')).toThrow(/outro computador/);
    signed[signed.length - 1]! ^= 1;
    expect(() => openIdentity(signed, signer.publicKey, '123')).toThrow();
  });
});

describe('conversa', () => {
  /** O computador de lá, como em `Encrypt::decode` e `new_split` do app. */
  function handshake() {
    const box = sodium.crypto_box_keypair();
    const { answer, cipher } = agree(identity('123', box.publicKey));
    const key = sodium.crypto_box_open_easy(
      answer.symmetricValue,
      new Uint8Array(24),
      answer.asymmetricValue,
      box.privateKey,
    );
    const seen = {
      initiator: answer.asymmetricValue,
      responder: box.publicKey,
      advertised: 1,
      picked: answer.kxVersion,
    };
    return { here: cipher, there: new Cipher(subkey(key, 2, seen), subkey(key, 1, seen)) };
  }

  it('os dois lados se entendem, na ordem', () => {
    const { here, there } = handshake();
    for (const text of ['um', 'dois', 'três']) {
      const data = new TextEncoder().encode(text);
      expect(there.open(here.seal(data))).toEqual(data);
      expect(here.open(there.seal(data))).toEqual(data);
    }
  });

  it('mensagem repetida, fora de ordem ou devolvida não abre', () => {
    const { here, there } = handshake();
    const first = here.seal(new Uint8Array(8));
    there.open(first);
    expect(() => there.open(first)).toThrow();
    const second = handshake();
    expect(() => second.here.open(second.here.seal(new Uint8Array(8)))).toThrow();
  });

  it('não aceita a troca antiga, que usa a mesma chave nos dois sentidos', () => {
    expect(() => agree(identity('1', new Uint8Array(32), 0))).toThrow(/antigo/);
  });
});
