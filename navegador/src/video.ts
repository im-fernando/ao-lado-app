import type { EncodedVideoFrame, VideoFrame as RemoteFrame } from './gerado/message_pb';

const CONFIG: VideoDecoderConfig = {
  // Nível alto de propósito: o de verdade vem no próprio vídeo, e este só diz até onde pode ir.
  codec: 'vp09.00.51.08',
  optimizeForLatency: true,
};

export async function canDecode(): Promise<boolean> {
  if (typeof VideoDecoder === 'undefined') return false;
  return (await VideoDecoder.isConfigSupported(CONFIG)).supported === true;
}

export type Area = { x: number; y: number; width: number; height: number };

/** A menor área em que todos cabem, cada um no lugar que tem na mesa. */
export function around(areas: Area[]): Area {
  const x = Math.min(...areas.map((a) => a.x));
  const y = Math.min(...areas.map((a) => a.y));
  return {
    x,
    y,
    width: Math.max(...areas.map((a) => a.x + a.width)) - x,
    height: Math.max(...areas.map((a) => a.y + a.height)) - y,
  };
}

/** Desenha o que chega: um monitor, ou todos na mesma imagem. */
export class Screen {
  private readonly monitors = new Map<number, Monitor>();
  /** Onde cada um entra na imagem. Vazio: um só, do tamanho dele. */
  private places = new Map<number, Area>();
  readonly stats = { frames: 0, bytes: 0, decodeMs: 0, dropped: 0 };
  /** A imagem mudou. */
  onPicture?: () => void;

  constructor(
    private readonly canvas: HTMLCanvasElement,
    /** Pede a imagem inteira de novo. */
    private readonly refresh: () => void,
  ) {}

  /** Todos juntos, ou, sem nada, de volta a um só. */
  arrange(areas: Area[] = []) {
    this.restart();
    if (areas.length === 0) return this.places.clear();
    const all = around(areas);
    this.places = new Map(areas.map((a, i) => [i, { ...a, x: a.x - all.x, y: a.y - all.y }]));
    this.resize(all.width, all.height);
  }

  private resize(width: number, height: number) {
    if (this.canvas.width === width && this.canvas.height === height) return;
    this.canvas.width = width;
    this.canvas.height = height;
  }

  /** Outro monitor ou imagem estragada: recomeça do próximo quadro inteiro. */
  restart() {
    this.close();
    this.monitors.clear();
  }

  show(frame: RemoteFrame) {
    if (frame.union.case !== 'vp9s') return;
    const { display } = frame;
    let monitor = this.monitors.get(display);
    if (!monitor) {
      const context = this.canvas.getContext('2d', { alpha: false, desynchronized: true });
      monitor = new Monitor(
        (picture) => {
          const place = this.places.get(display);
          if (place) context?.drawImage(picture, place.x, place.y, place.width, place.height);
          else {
            this.resize(picture.displayWidth, picture.displayHeight);
            context?.drawImage(picture, 0, 0);
          }
          this.onPicture?.();
        },
        this.refresh,
        this.stats,
      );
      this.monitors.set(display, monitor);
    }
    for (const part of frame.union.value.frames) monitor.decode(part);
  }

  close() {
    for (const monitor of this.monitors.values()) monitor.close();
  }
}

/** O vídeo de um monitor. Cada um tem o seu: a diferença só vale em cima do quadro anterior dele. */
class Monitor {
  private decoder?: VideoDecoder;
  private started = false;
  private clock = 0;
  private readonly sentAt = new Map<number, number>();

  constructor(
    private readonly draw: (picture: VideoFrame) => void,
    private readonly refresh: () => void,
    private readonly stats: Screen['stats'],
  ) {}

  private open(): VideoDecoder {
    const decoder = new VideoDecoder({
      output: (picture) => {
        this.draw(picture);
        this.stats.frames += 1;
        this.stats.decodeMs += performance.now() - (this.sentAt.get(picture.timestamp) ?? 0);
        this.sentAt.delete(picture.timestamp);
        picture.close();
      },
      error: () => this.recover(),
    });
    decoder.configure(CONFIG);
    return decoder;
  }

  private recover() {
    this.close();
    this.decoder = undefined;
    this.started = false;
    this.sentAt.clear();
    this.refresh();
  }

  decode(part: EncodedVideoFrame) {
    // Sem o quadro inteiro não há em cima do que desenhar a diferença.
    if (!this.started && !part.key) {
      this.stats.dropped += 1;
      return;
    }
    this.decoder ??= this.open();
    this.started = true;
    this.clock += 1;
    this.sentAt.set(this.clock, performance.now());
    this.stats.bytes += part.data.length;
    try {
      this.decoder.decode(
        new EncodedVideoChunk({
          type: part.key ? 'key' : 'delta',
          timestamp: this.clock,
          data: part.data as Uint8Array<ArrayBuffer>,
        }),
      );
    } catch {
      this.recover();
    }
  }

  close() {
    if (this.decoder && this.decoder.state !== 'closed') this.decoder.close();
  }
}
