import { fitted } from './quadro';
import { moment } from './texto';

type Writer = { write(data: Blob): Promise<void>; close(): Promise<void> };
type SavePicker = (options: {
  suggestedName: string;
  types: { description: string; accept: Record<string, string[]> }[];
}) => Promise<{ createWritable(): Promise<Writer>; remove?(): Promise<void> }>;

/**
 * O MP4 vem antes porque abre com dois cliques em qualquer computador e já diz quanto dura. O WebM
 * que o navegador grava não traz a duração: fica para quem não sabe fazer o outro.
 */
const FORMATS = [
  { type: 'video/mp4;codecs=avc1.640034', extension: 'mp4' },
  { type: 'video/mp4;codecs=vp9', extension: 'mp4' },
  { type: 'video/webm;codecs=vp9', extension: 'webm' },
  { type: 'video/webm', extension: 'webm' },
];
const format = () => FORMATS.find(({ type }) => MediaRecorder.isTypeSupported(type));

export const canRecord = () => typeof MediaRecorder !== 'undefined' && format() !== undefined;

/** Quinze por segundo bastam para uma tela, e sobra computador para o acesso. */
const GAP = 1_000 / 15;
/** De quanto em quanto tempo o que foi gravado vai para o arquivo. */
const SLICE = 1_000;
/** O último quadro ainda leva um instante até chegar em quem grava. */
const LAST_FRAME = 200;
const LARGEST = { width: 3_840, height: 2_160 };

export type RecordingEvents = {
  onChange: () => void;
  /** Conta ao outro lado que começou ou parou. */
  onTell: (on: boolean) => void;
  /** Parou sem a pessoa pedir, e o que havia está salvo. */
  onCut: (why: string) => void;
  onProblem: (text: string) => void;
};

/** Grava a imagem de lá num arquivo deste computador. Nada passa por servidor. */
export class Recording {
  state: 'idle' | 'choosing' | 'recording' | 'saving' | 'saved' = 'idle';
  private startedAt = 0;
  private drawnAt = 0;
  private pending = 0;
  private still = 0;
  private recorder?: MediaRecorder;
  private writer?: Writer;
  private saving = Promise.resolve();
  /** Tamanho fixo: o vídeo estraga se a imagem mudar de tamanho no meio, como ao trocar de monitor. */
  private readonly copy = document.createElement('canvas');

  constructor(
    private readonly screen: HTMLCanvasElement,
    private readonly events: RecordingEvents,
  ) {}

  get on() {
    return this.state === 'recording';
  }

  /** Sem arquivo aberto: fechar a página agora perderia tudo. */
  get isOnlyInMemory() {
    return (this.on || this.state === 'saving') && !this.writer;
  }

  get elapsed() {
    return performance.now() - this.startedAt;
  }

  /** Precisa vir de um clique: é o navegador que pergunta onde salvar. */
  async start() {
    const chosen = format();
    if (!chosen || (this.state !== 'idle' && this.state !== 'saved')) return;
    this.state = 'choosing';
    const name = `Acesso ${moment(new Date())}.${chosen.extension}`;
    try {
      const picker = (window as { showSaveFilePicker?: SavePicker }).showSaveFilePicker;
      if (picker) {
        const type = chosen.type.split(';')[0] as string;
        const file = await picker.call(window, {
          suggestedName: name,
          types: [{ description: 'Vídeo', accept: { [type]: [`.${chosen.extension}`] } }],
        });
        // O acesso acabou com a janela de salvar aberta: não deixa um arquivo vazio para trás.
        if (this.state !== 'choosing') {
          this.events.onProblem('O acesso parou antes de a gravação começar.');
          return void file.remove?.().catch(() => {});
        }
        this.writer = await file.createWritable();
        if (this.state !== 'choosing') return void this.writer.close().catch(() => {});
      }
      this.record(chosen.type, name);
    } catch (error) {
      this.release();
      this.become('idle');
      if ((error as Error).name === 'AbortError') return;
      this.events.onProblem('Não deu para começar a gravar. Tente salvar em outra pasta.');
    }
  }

  private record(mimeType: string, name: string) {
    const { width, height } = this.screen;
    const scale = Math.min(1, LARGEST.width / width, LARGEST.height / height);
    // O MP4 só aceita lados pares. Sobra um ponto preto em vez de encolher e embaçar a imagem.
    this.copy.width = Math.ceil((width * scale) / 2) * 2;
    this.copy.height = Math.ceil((height * scale) / 2) * 2;
    this.draw();
    const options = {
      mimeType,
      videoBitsPerSecond: Math.max(1_000_000, this.copy.width * this.copy.height * 1.2),
      // Só vai para o arquivo o que um quadro inteiro fecha: a página que some perde os últimos segundos.
      videoKeyFrameIntervalDuration: 2_000,
    };
    const recorder = new MediaRecorder(this.copy.captureStream(), options);
    const { writer } = this;
    const parts: Blob[] = [];
    let broken = false;
    const fail = () => {
      if (broken) return;
      broken = true;
      void this.stop();
    };
    recorder.ondataavailable = ({ data }) => {
      if (data.size === 0) return;
      if (writer) writer.write(data).catch(fail);
      else parts.push(data);
    };
    recorder.onerror = fail;
    const stopped = new Promise((resolve) => {
      recorder.onstop = resolve;
    });
    this.saving = stopped.then(async () => {
      try {
        if (writer) await writer.close();
        else download(new Blob(parts, { type: mimeType }), name);
      } catch {
        broken = true;
      }
      this.release();
      this.become(broken ? 'idle' : 'saved');
      if (broken) {
        this.events.onProblem('A gravação parou e pode não ter sido salva. Veja se há espaço no disco.');
        return;
      }
      setTimeout(() => {
        if (this.state === 'saved') this.become('idle');
      }, 5_000);
    });
    recorder.start(SLICE);
    this.recorder = recorder;
    this.startedAt = performance.now();
    // Tela parada não manda quadro, e sem quadro o vídeo ficaria mais curto que o acesso.
    this.still = window.setInterval(() => {
      if (performance.now() - this.drawnAt >= 900) this.draw();
    }, 1_000);
    this.become('recording');
    this.events.onTell(true);
  }

  /** Chegou imagem nova. */
  touch() {
    if (!this.on || this.pending) return;
    const wait = Math.max(0, GAP - (performance.now() - this.drawnAt));
    this.pending = window.setTimeout(() => {
      this.pending = 0;
      this.draw();
    }, wait);
  }

  private draw() {
    const { copy, screen } = this;
    const context = copy.getContext('2d', { alpha: false });
    const { width, height } = fitted(screen, copy);
    if (context && (width < copy.width || height < copy.height)) {
      context.fillRect(0, 0, copy.width, copy.height);
    }
    const x = Math.floor((copy.width - width) / 2);
    const y = Math.floor((copy.height - height) / 2);
    context?.drawImage(screen, x, y, width, height);
    this.drawnAt = performance.now();
  }

  /** Para e salva. Termina quando o arquivo está pronto. */
  stop(why?: string): Promise<void> {
    if (this.state === 'choosing') this.become('idle');
    if (!this.on) return this.saving;
    // Leva a duração até agora, mesmo com a tela parada.
    this.draw();
    this.become('saving');
    this.events.onTell(false);
    setTimeout(() => this.recorder?.stop(), LAST_FRAME);
    if (why) {
      void this.saving.then(() => {
        if (this.state === 'saved') this.events.onCut(why);
      });
    }
    return this.saving;
  }

  /** A página está sumindo e não dá tempo de esperar nada: fecha o arquivo com o que já foi. */
  abandon() {
    void this.writer?.close().catch(() => {});
  }

  private release() {
    clearInterval(this.still);
    clearTimeout(this.pending);
    this.pending = 0;
    for (const track of this.recorder?.stream.getTracks() ?? []) track.stop();
    this.recorder = undefined;
    this.writer = undefined;
  }

  private become(state: Recording['state']) {
    this.state = state;
    this.events.onChange();
  }
}

function download(video: Blob, name: string) {
  const link = document.createElement('a');
  link.href = URL.createObjectURL(video);
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
}
