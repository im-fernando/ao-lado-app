import type { AudioFormat } from './gerado/message_pb';

/** O Chrome e o Edge têm, e o TypeScript ainda não conhece. */
declare const MediaStreamTrackProcessor: new (from: { track: MediaStreamTrack }) => {
  readable: ReadableStream<AudioData>;
};

const RATE = 48_000;
/** Folga para a rede: menos que isto falha, mais que isto as pessoas se atropelam falando. */
const CUSHION = 0.08;
const LATE = 0.4;

export const canTalk = () =>
  typeof AudioEncoder !== 'undefined' &&
  typeof MediaStreamTrackProcessor !== 'undefined' &&
  navigator.mediaDevices !== undefined;

/** O som que vem de lá: do computador ou, numa chamada, do microfone. */
export class Speaker {
  private context?: AudioContext;
  private decoder?: AudioDecoder;
  private next = 0;
  private clock = 0;

  /** Precisa vir de um clique, senão o navegador deixa mudo. */
  open() {
    this.context ??= new AudioContext({ sampleRate: RATE, latencyHint: 'interactive' });
    void this.context.resume();
  }

  /** De lá avisam o formato ao começar, e de novo quando trocam de aparelho. */
  tune({ sampleRate, channels }: Pick<AudioFormat, 'sampleRate' | 'channels'>) {
    this.reset();
    const decoder = new AudioDecoder({
      output: (sound) => this.play(sound),
      error: () => {
        // Um pedaço estragado: segue do próximo, no mesmo formato.
        if (this.decoder === decoder) this.tune({ sampleRate, channels });
      },
    });
    decoder.configure({ codec: 'opus', sampleRate, numberOfChannels: channels });
    this.decoder = decoder;
  }

  hear(data: Uint8Array) {
    if (!this.context || this.decoder?.state !== 'configured') return;
    this.clock += 1;
    this.decoder.decode(
      new EncodedAudioChunk({
        type: 'key',
        timestamp: this.clock,
        data: data as Uint8Array<ArrayBuffer>,
      }),
    );
  }

  private play(sound: AudioData) {
    const { context } = this;
    if (context && sound.numberOfFrames > 0) {
      const buffer = context.createBuffer(
        sound.numberOfChannels,
        sound.numberOfFrames,
        sound.sampleRate,
      );
      for (let i = 0; i < sound.numberOfChannels; i += 1) {
        sound.copyTo(buffer.getChannelData(i), { planeIndex: i, format: 'f32-planar' });
      }
      const now = context.currentTime;
      // A rede segurou e soltou tudo junto: pula, em vez de ficar atrasado até o fim.
      if (this.next > now + LATE) {
        sound.close();
        return;
      }
      if (this.next < now) this.next = now + CUSHION;
      const source = context.createBufferSource();
      source.buffer = buffer;
      source.connect(context.destination);
      source.start(this.next);
      this.next += buffer.duration;
    }
    sound.close();
  }

  private reset() {
    const old = this.decoder;
    this.decoder = undefined;
    if (old && old.state !== 'closed') old.close();
    this.next = 0;
  }

  close() {
    this.reset();
    void this.context?.close();
    this.context = undefined;
  }
}

/** O microfone daqui, em pedaços prontos para mandar. */
export class Microphone {
  private context?: AudioContext;
  private volume?: GainNode;
  private encoder?: AudioEncoder;

  private constructor(private readonly source: MediaStream) {}

  /** O navegador pergunta à pessoa. Recusou, ou não há microfone: lança. */
  static async ask(): Promise<Microphone> {
    const audio = { echoCancellation: true, noiseSuppression: true, autoGainControl: true };
    return new Microphone(await navigator.mediaDevices.getUserMedia({ audio }));
  }

  /** Tiraram o aparelho no meio. */
  onLost(tell: () => void) {
    for (const track of this.source.getTracks()) track.onended = tell;
  }

  start(send: (data: Uint8Array) => void) {
    // Passa pelo contexto para sair sempre igual, seja qual for o microfone.
    const context = new AudioContext({ sampleRate: RATE });
    const volume = context.createGain();
    const out = new MediaStreamAudioDestinationNode(context, { channelCount: 1 });
    context.createMediaStreamSource(this.source).connect(volume).connect(out);
    void context.resume();
    const encoder = new AudioEncoder({
      output: (chunk) => {
        const data = new Uint8Array(chunk.byteLength);
        chunk.copyTo(data);
        send(data);
      },
      error: () => this.close(),
    });
    encoder.configure({
      codec: 'opus',
      sampleRate: RATE,
      numberOfChannels: 1,
      bitrate: 32_000,
      opus: { application: 'voip', frameDuration: 20_000 } as OpusEncoderConfig,
    });
    Object.assign(this, { context, volume, encoder });
    const track = out.stream.getAudioTracks()[0] as MediaStreamTrack;
    void this.pump(new MediaStreamTrackProcessor({ track }).readable, encoder);
  }

  private async pump(sounds: ReadableStream<AudioData>, encoder: AudioEncoder) {
    const reader = sounds.getReader();
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return;
      if (encoder.state === 'configured') encoder.encode(value);
      value.close();
      if (encoder.state === 'closed') return void reader.cancel().catch(() => {});
    }
  }

  /** Continua mandando, em silêncio: do outro lado a chamada não parece ter caído. */
  set muted(on: boolean) {
    if (this.volume) this.volume.gain.value = on ? 0 : 1;
  }

  close() {
    for (const track of this.source.getTracks()) track.stop();
    if (this.encoder && this.encoder.state !== 'closed') this.encoder.close();
    if (this.context?.state !== 'closed') void this.context?.close();
  }
}

/** Ninguém atendeu em tanto tempo: não deve haver ninguém na frente do computador. */
const RINGS = 45_000;

export type Line = {
  /** `at` volta na resposta: é como se sabe que ela é desta chamada. */
  ask: (at: bigint) => void;
  /** Avisa o formato, e daí em diante manda o som. */
  start: () => void;
  send: (data: Uint8Array) => void;
  hangUp: () => void;
  /** O som de lá só vem quando alguém pede. */
  listen: (on: boolean) => void;
};
export type CallEvents = { onChange: () => void; onProblem: (text: string) => void };
type Mic = Pick<Microphone, 'start' | 'close' | 'onLost' | 'muted'>;

/** A chamada: daqui se chama, de lá se atende. */
export class Call {
  state: 'idle' | 'asking' | 'ringing' | 'talking' = 'idle';
  private at = 0n;
  private mic?: Mic;
  private line?: Line;
  private limit = 0;
  private since = 0;
  private silent = false;

  constructor(
    private readonly events: CallEvents,
    private readonly askMic: () => Promise<Mic> = () => Microphone.ask(),
  ) {}

  get elapsed() {
    return Date.now() - this.since;
  }

  get muted() {
    return this.silent;
  }

  set muted(on: boolean) {
    this.silent = on;
    if (this.mic) this.mic.muted = on;
    this.events.onChange();
  }

  /** O microfone vem antes: chamar para depois descobrir que não há como falar seria pior. */
  async start(line: Line) {
    if (this.state !== 'idle') return;
    this.line = line;
    this.become('asking');
    let mic: Mic;
    try {
      mic = await this.askMic();
    } catch (error) {
      if (this.line !== line) return;
      this.finish();
      this.events.onProblem(
        (error as Error).name === 'NotFoundError'
          ? 'Não achei microfone neste computador.'
          : 'O navegador não deixou usar o microfone. Libere no cadeado do endereço.',
      );
      return;
    }
    // Desistiu, ou o acesso caiu, com a pergunta aberta.
    if (this.line !== line) return mic.close();
    this.mic = mic;
    this.at = BigInt(Date.now());
    line.ask(this.at);
    this.limit = window.setTimeout(() => this.hangUp('Ninguém atendeu a chamada.'), RINGS);
    this.become('ringing');
  }

  answered(accepted: boolean, at: bigint) {
    const { line, mic } = this;
    if (this.state !== 'ringing' || at !== this.at || !line || !mic) return;
    clearTimeout(this.limit);
    if (!accepted) {
      this.finish();
      return this.events.onProblem('Recusaram a chamada.');
    }
    this.since = Date.now();
    line.listen(true);
    line.start();
    mic.start(line.send);
    mic.onLost(() => this.hangUp('O microfone foi desligado, e a chamada terminou.'));
    this.become('talking');
  }

  hangUp(why?: string) {
    if (this.state === 'idle') return;
    if (this.state !== 'asking') this.line?.hangUp();
    this.finish();
    if (why) this.events.onProblem(why);
  }

  /** Desligaram de lá. */
  closedThere() {
    if (this.state === 'talking') this.events.onProblem('Desligaram a chamada.');
    if (this.state !== 'idle') this.finish();
  }

  /** O acesso acabou, e não há mais para quem avisar. */
  lost() {
    if (this.state !== 'idle') this.finish();
  }

  private finish() {
    clearTimeout(this.limit);
    if (this.state === 'talking') this.line?.listen(false);
    this.mic?.close();
    this.mic = undefined;
    this.line = undefined;
    this.silent = false;
    this.become('idle');
  }

  private become(state: Call['state']) {
    this.state = state;
    this.events.onChange();
  }
}
