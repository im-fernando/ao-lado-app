/**
 * Quando o caminho normal nem chega ao computador, pede ao site um passe para o caminho de reserva. Se ele
 * também não servir, o que se mostra é a primeira falha, como se ninguém tivesse tentado de novo.
 */
export class SecondTry<T> {
  private failure?: { shown: T };

  constructor(private readonly ask: (backup: boolean) => void) {}

  /** Sempre pelo caminho normal. */
  start() {
    this.failure = undefined;
    this.ask(false);
  }

  /** Não chegou ao computador. Devolve o que mostrar, ou nada enquanto ainda se tenta. */
  missed(shown: T): T | undefined {
    if (this.failure) return this.refused();
    this.failure = { shown };
    this.ask(true);
    return undefined;
  }

  /** Veio um passe. Sem a reserva que se pediu, o site é de antes dela: vale a falha. */
  granted(backup: boolean): T | undefined {
    return backup ? undefined : this.refused();
  }

  /** O site recusou. Devolve a falha do caminho normal, se foi ela que trouxe até aqui. */
  refused(): T | undefined {
    const shown = this.failure?.shown;
    this.failure = undefined;
    return shown;
  }
}
