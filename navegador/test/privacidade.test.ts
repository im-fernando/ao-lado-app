import { create } from '@bufbuild/protobuf';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
  BackNotification_BlockInputState as Block,
  BackNotificationSchema,
  BackNotification_PrivacyModeState as Hide,
} from '../src/gerado/message_pb';
import { hidingWays, Privacy } from '../src/privacidade';

const events = {
  hide: vi.fn(),
  block: vi.fn(),
  onChange: vi.fn(),
  onProblem: vi.fn(),
  onSolved: vi.fn(),
  onTaken: vi.fn(),
};
let privacy: Privacy;
beforeEach(() => {
  vi.clearAllMocks();
  vi.spyOn(console, 'warn').mockImplementation(() => {});
  privacy = new Privacy(events);
  privacy.mayHide = privacy.mayBlock = true;
});
const hideAnswer = (state: Hide, implKey = 'mag') =>
  privacy.receive(
    create(BackNotificationSchema, { union: { case: 'privacyModeState', value: state }, implKey }),
  );
const blockAnswer = (state: Block) =>
  privacy.receive(create(BackNotificationSchema, { union: { case: 'blockInputState', value: state } }));

describe('esconder a tela de lá', () => {
  it('só diz que escondeu depois de o outro lado confirmar', () => {
    privacy.hide('mag', 0);
    expect(events.hide).toHaveBeenCalledWith('mag', true);
    expect([privacy.hidden, privacy.isWaiting]).toEqual([false, true]);
    hideAnswer(Hide.PrvOnSucceeded);
    expect([privacy.hidden, privacy.isWaiting]).toEqual([true, false]);
    privacy.show();
    expect(events.hide).toHaveBeenLastCalledWith('mag', false);
    expect(privacy.hidden).toBe(true);
    hideAnswer(Hide.PrvOffSucceeded);
    expect(privacy.hidden).toBe(false);
    expect(events.onProblem).not.toHaveBeenCalled();
  });

  it.each([Hide.PrvOnFailed, Hide.PrvOnFailedPlugin, Hide.PrvNotSupported, Hide.PrvOnFailedDenied])(
    'falha %i avisa, e a tela não consta como escondida',
    (state) => {
      privacy.hide('mag', 0);
      hideAnswer(state);
      expect(privacy.hidden).toBe(false);
      expect(events.onProblem).toHaveBeenCalledOnce();
    },
  );

  it('dar certo depois de falhar tira o aviso antigo', () => {
    privacy.hide('mag', 0);
    hideAnswer(Hide.PrvOnFailed);
    expect(events.onSolved).not.toHaveBeenCalled();
    privacy.hide('mag', 0);
    hideAnswer(Hide.PrvOnSucceeded);
    expect(events.onSolved).toHaveBeenCalledOnce();
  });

  it('alguém mostrou de lá: avisa na hora e não esconde de novo sozinho', () => {
    privacy.hide('mag', 0);
    hideAnswer(Hide.PrvOnSucceeded);
    hideAnswer(Hide.PrvOffByPeer);
    expect(privacy.hidden).toBe(false);
    expect(events.onProblem).toHaveBeenCalledOnce();
    privacy.lost();
    privacy.restore();
    expect(events.hide).toHaveBeenCalledOnce();
  });

  it('a conexão caiu: avisa que ficou à vista, esconde e bloqueia de novo', () => {
    privacy.hide('mag', 0);
    hideAnswer(Hide.PrvOnSucceeded);
    privacy.block(true);
    blockAnswer(Block.BlkOnSucceeded);
    privacy.lost();
    expect([privacy.hidden, privacy.blocked]).toEqual([false, false]);
    privacy.restore();
    expect(events.onProblem).toHaveBeenCalledWith(expect.stringContaining('ficou à vista'));
    expect(events.hide).toHaveBeenCalledTimes(2);
    expect(events.block).toHaveBeenLastCalledWith(true);
    expect(privacy.hidden).toBe(false);
  });

  it('entrar de novo por conta própria começa do zero', () => {
    privacy.hide('mag', 0);
    hideAnswer(Hide.PrvOnSucceeded);
    privacy.forget();
    privacy.mayHide = true;
    privacy.restore();
    expect(events.hide).toHaveBeenCalledOnce();
  });

  it('outra pessoa já escondeu', () => {
    hideAnswer(Hide.PrvOnByOther);
    expect(events.onTaken).toHaveBeenCalledOnce();
  });

  it('o monitor de mentira pede o monitor 1 e não deixa trocar', () => {
    privacy.hide('privacy_mode_impl_virtual_display', 1);
    expect(events.hide).not.toHaveBeenCalled();
    privacy.hide('privacy_mode_impl_virtual_display', 0);
    hideAnswer(Hide.PrvOnSucceeded, 'privacy_mode_impl_virtual_display');
    expect(privacy.locksDisplay).toBe(true);
  });
});

it('bloqueio que falha não consta como bloqueado', () => {
  privacy.block(true);
  blockAnswer(Block.BlkOnFailed);
  expect(privacy.blocked).toBe(false);
  expect(events.onProblem).toHaveBeenCalledOnce();
});

it('lê os jeitos que o computador anuncia', () => {
  expect(
    hidingWays('{"supported_privacy_mode_impl":[["a","dica"],["b","dica"]],"outro":1}'),
  ).toEqual(['a', 'b']);
  expect([hidingWays(''), hidingWays('{}'), hidingWays('{"supported_privacy_mode_impl":3}')]).toEqual(
    [[], [], []],
  );
});
