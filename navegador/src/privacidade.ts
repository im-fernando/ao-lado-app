import {
  BackNotification_BlockInputState as Block,
  type BackNotification,
  BackNotification_PrivacyModeState as Hide,
} from './gerado/message_pb';

/** O jeito 2 troca o monitor de lá por um de mentira; os outros deixam escolher o monitor. */
const VIRTUAL_DISPLAY = 'privacy_mode_impl_virtual_display';

export type PrivacyEvents = {
  hide: (way: string, on: boolean) => void;
  block: (on: boolean) => void;
  /** Mudou o que se mostra. */
  onChange: () => void;
  /** Não saiu como a pessoa pediu, e ela precisa saber já. */
  onProblem: (text: string) => void;
  /** Deu certo: um aviso de falha antigo diria o contrário do que está acontecendo. */
  onSolved: () => void;
  /** Outra pessoa escondeu a tela: o computador só atende a ela. */
  onTaken: () => void;
};

/**
 * Esconder a tela de lá e bloquear o mouse e o teclado de lá. O que vale é o que o outro lado
 * confirmou: dizer "escondida" antes da resposta deixaria a pessoa trabalhar à vista.
 */
export class Privacy {
  /** Os jeitos que aquele computador aceita, na ordem em que ele prefere. */
  ways: string[] = [];
  mayHide = false;
  mayBlock = false;
  private way?: string;
  private waiting = false;
  blocked = false;
  /** O que a pessoa pediu, para refazer se a conexão cair no meio. */
  private readonly wants = { way: undefined as string | undefined, block: false };

  constructor(private events: PrivacyEvents) {}

  get hidden(): boolean {
    return this.way !== undefined;
  }

  get isWaiting(): boolean {
    return this.waiting;
  }

  /** Com a tela escondida pelo monitor de mentira não há outro para onde ir. */
  get locksDisplay(): boolean {
    return this.way === VIRTUAL_DISPLAY;
  }

  hide(way: string, currentDisplay: number) {
    if (way === VIRTUAL_DISPLAY && currentDisplay !== 0) {
      return this.events.onProblem('Este jeito só funciona no monitor 1. Troque de monitor antes.');
    }
    this.wants.way = way;
    this.waiting = true;
    this.events.hide(way, true);
    this.events.onChange();
  }

  show() {
    this.wants.way = undefined;
    if (!this.way) return;
    this.waiting = true;
    this.events.hide(this.way, false);
    this.events.onChange();
  }

  block(on: boolean) {
    this.wants.block = on;
    this.events.block(on);
  }

  /** A conexão caiu: lá, tudo volta ao normal sozinho. */
  lost() {
    this.way = undefined;
    this.waiting = false;
    this.blocked = false;
  }

  /** Voltou. O que estava escondido ficou à vista nesse meio-tempo, e a pessoa precisa saber. */
  restore() {
    const { way, block } = this.wants;
    if (way && this.mayHide) {
      this.events.onProblem('A conexão caiu, e a tela de lá ficou à vista. Escondendo de novo…');
      this.hide(way, 0);
    }
    if (block && this.mayBlock) this.block(true);
  }

  forget() {
    this.lost();
    this.wants.way = undefined;
    this.wants.block = false;
    this.mayHide = this.mayBlock = false;
  }

  receive({ union, implKey, details }: BackNotification) {
    if (union.case === 'privacyModeState') this.hideAnswered(union.value, implKey, details);
    if (union.case === 'blockInputState') this.blockAnswered(union.value);
    this.events.onChange();
  }

  private hideAnswered(state: Hide, way: string, details: string) {
    if (state === Hide.PrvOnByOther) return this.events.onTaken();
    this.waiting = false;
    switch (state) {
      case Hide.PrvOnSucceeded:
        this.way = way || this.wants.way;
        this.events.onSolved();
        // Mostrou de novo antes de a resposta chegar.
        if (!this.wants.way) this.show();
        return;
      case Hide.PrvOffSucceeded:
        this.way = undefined;
        this.events.onSolved();
        return;
      case Hide.PrvOffFailed:
        return this.events.onProblem('Não deu para mostrar a tela de lá de novo. Tente outra vez.');
      case Hide.PrvOffByPeer:
      case Hide.PrvOffUnknown:
        this.way = undefined;
        this.wants.way = undefined;
        return this.events.onProblem('A tela de lá está à vista de novo. Alguém de lá a mostrou.');
      default:
        this.way = undefined;
        this.wants.way = undefined;
        // O texto do motor é em inglês, para quem conserta.
        if (details) console.warn('Esconder a tela:', details);
        this.events.onProblem(
          state === Hide.PrvNotSupported
            ? 'Este computador não aceita esconder a tela.'
            : state === Hide.PrvOnFailedDenied
              ? 'Seu acesso não permite esconder a tela deste computador.'
              : 'A tela de lá NÃO foi escondida.',
        );
    }
  }

  private blockAnswered(state: Block) {
    if (state === Block.BlkOnSucceeded || state === Block.BlkOffSucceeded) {
      // Sem limpar o aviso: ele pode estar dizendo que a tela continua à vista.
      this.blocked = state === Block.BlkOnSucceeded;
    }
    if (state === Block.BlkOnFailed) {
      this.blocked = false;
      this.wants.block = false;
      this.events.onProblem('O mouse e o teclado de lá NÃO foram bloqueados.');
    }
    if (state === Block.BlkOffFailed) {
      this.events.onProblem('O mouse e o teclado de lá continuam bloqueados. Tente outra vez.');
    }
  }
}

/** `[["privacy_mode_impl_mag", "…"], …]`, dentro do JSON que o app de lá anuncia. */
export function hidingWays(additions: string): string[] {
  try {
    const listed: unknown = JSON.parse(additions).supported_privacy_mode_impl;
    if (!Array.isArray(listed)) return [];
    return listed.map((pair: unknown) => (Array.isArray(pair) ? pair[0] : pair)).filter(
      (way): way is string => typeof way === 'string',
    );
  } catch {
    return [];
  }
}
