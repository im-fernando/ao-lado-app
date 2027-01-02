/**
 * A mesma troca de chaves do app (`libs/hbb_common/src/tcp.rs`): o servidor de encontro assina a
 * identidade do computador, e o computador assina a chave desta conversa. O repasse só vê cifra.
 */
import { create, fromBinary, toBinary } from '@bufbuild/protobuf';
import sodium from 'libsodium-wrappers';

import { type PublicKey, PublicKeySchema } from './gerado/message_pb';
import { type IdPk, IdPkSchema } from './gerado/rendezvous_pb';

const LATEST_KX = 1;
const CONTEXT = new TextEncoder().encode('rdkx-spl');
const INITIATOR = 1;
const RESPONDER = 2;

export const ready = () => sodium.ready;

export function fromBase64(text: string): Uint8Array {
  return sodium.from_base64(text, sodium.base64_variants.ORIGINAL);
}

/** A assinatura confere, mas é de outro computador. */
export class OtherComputer extends Error {
  constructor() {
    super('A identidade é de outro computador.');
  }
}

/** Lança se a assinatura não confere: seguir sem ela seria falar com quem estiver no meio. */
export function openIdentity(signed: Uint8Array, key: Uint8Array, engineId: string): IdPk {
  const identity = fromBinary(IdPkSchema, sodium.crypto_sign_open(signed, key));
  if (identity.id !== engineId) throw new OtherComputer();
  if (identity.pk.length !== 32) throw new Error('Chave de tamanho errado.');
  return identity;
}

export type Transcript = {
  initiator: Uint8Array;
  responder: Uint8Array;
  advertised: number;
  picked: number;
};

const littleEndian = (value: number) => new Uint8Array(new Uint32Array([value]).buffer);

export function subkey(key: Uint8Array, direction: number, t: Transcript): Uint8Array {
  const state = sodium.crypto_generichash_init(key, 32);
  for (const part of [
    CONTEXT,
    new Uint8Array([direction]),
    littleEndian(t.advertised),
    littleEndian(t.picked),
    t.initiator,
    t.responder,
  ]) {
    sodium.crypto_generichash_update(state, part);
  }
  return sodium.crypto_generichash_final(state, 32);
}

/** Um contador por sentido, e uma chave por sentido: o mesmo número nunca cifra duas coisas. */
export class Cipher {
  private sent = 0n;
  private received = 0n;
  private readonly nonce = new Uint8Array(24);

  constructor(
    private readonly sendKey: Uint8Array,
    private readonly receiveKey: Uint8Array,
  ) {}

  private count(value: bigint): Uint8Array {
    new DataView(this.nonce.buffer).setBigUint64(0, value, true);
    return this.nonce;
  }

  seal(data: Uint8Array): Uint8Array {
    this.sent += 1n;
    return sodium.crypto_secretbox_easy(data, this.count(this.sent), this.sendKey);
  }

  open(data: Uint8Array): Uint8Array {
    // Igual ao app: mensagem vazia não é cifrada.
    if (data.length <= 1) return data;
    this.received += 1n;
    return sodium.crypto_secretbox_open_easy(data, this.count(this.received), this.receiveKey);
  }
}

/** Responde à identidade do computador com a chave desta conversa, fechada só para ele. */
export function agree(their: IdPk): { answer: PublicKey; cipher: Cipher } {
  // A versão antiga usa a mesma chave nos dois sentidos. Todo app nosso já fala a nova.
  if (their.kxVersion < LATEST_KX) throw new Error('O Ao Lado deste computador é antigo.');
  const ours = sodium.crypto_box_keypair();
  const key = sodium.crypto_secretbox_keygen();
  const sealed = sodium.crypto_box_easy(key, new Uint8Array(24), their.pk, ours.privateKey);
  const transcript = {
    initiator: ours.publicKey,
    responder: their.pk,
    advertised: their.kxVersion,
    picked: LATEST_KX,
  };
  return {
    answer: create(PublicKeySchema, {
      asymmetricValue: ours.publicKey,
      symmetricValue: sealed,
      kxVersion: LATEST_KX,
    }),
    cipher: new Cipher(subkey(key, INITIATOR, transcript), subkey(key, RESPONDER, transcript)),
  };
}

export const encodeIdentity = (identity: IdPk) => toBinary(IdPkSchema, identity);
