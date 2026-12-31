const EVERY = 10_000;
/** Reiniciar com atualização do Windows passa de dez minutos. Além disto, alguém desligou. */
const LIMIT = 15 * 60_000;

type Events = {
  onTry: () => void;
  /** Uma vez por segundo, com quantos segundos já esperou. */
  onTick: (seconds: number) => void;
  onGiveUp: () => void;
};

/** O computador está reiniciando ou desligado: tenta entrar de tempos em tempos, sem ninguém clicar. */
export class Waiting {
  private since = 0;
  private next = 0;
  private tick = 0;
  constructor(private readonly events: Events) {}

  get on(): boolean {
    return this.since > 0;
  }

  /** Não achou o computador. A primeira vez começa a espera; as outras marcam a próxima tentativa. */
  missed(): void {
    clearTimeout(this.next);
    if (!this.on) {
      this.since = Date.now();
      this.tick = window.setInterval(() => this.events.onTick(this.seconds), 1_000);
      this.events.onTick(0);
    }
    if (Date.now() - this.since >= LIMIT) {
      this.stop();
      this.events.onGiveUp();
      return;
    }
    this.next = window.setTimeout(this.events.onTry, EVERY);
  }

  tryNow(): void {
    clearTimeout(this.next);
    this.events.onTry();
  }

  stop(): void {
    clearTimeout(this.next);
    clearInterval(this.tick);
    this.since = 0;
  }

  private get seconds(): number {
    return Math.floor((Date.now() - this.since) / 1_000);
  }
}
