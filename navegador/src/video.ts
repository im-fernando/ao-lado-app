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

/** Desenha o que chega. */
export class Screen {
  private decoder?: VideoDecoder;
  private started = false;
  private clock = 0;
  readonly stats = { frames: 0, bytes: 0, decodeMs: 0, dropped: 0 };
  private readonly sentAt = new Map<number, number>();

  constructor(
    private readonly canvas: HTMLCanvasElement,
    /** Pede a imagem inteira de novo. */
    private readonly refresh: () => void,
  ) {}

  private open(): VideoDecoder {
    const context = this.canvas.getContext('2d', { alpha: false, desynchronized: true });
    const decoder = new VideoDecoder({
      output: (frame) => {
        if (this.canvas.width !== frame.displayWidth || this.canvas.height !== frame.displayHeight) {
          this.canvas.width = frame.displayWidth;
          this.canvas.height = frame.displayHeight;
        }
        context?.drawImage(frame, 0, 0);
        this.stats.frames += 1;
        this.stats.decodeMs += performance.now() - (this.sentAt.get(frame.timestamp) ?? 0);
        this.sentAt.delete(frame.timestamp);
        frame.close();
      },
      error: () => {
        this.restart();
        this.refresh();
      },
    });
    decoder.configure(CONFIG);
    return decoder;
  }

  /** Outro monitor ou imagem estragada: recomeça do próximo quadro inteiro. */
  restart() {
    this.close();
    this.decoder = undefined;
    this.started = false;
    this.sentAt.clear();
  }

  show(frame: RemoteFrame) {
    if (frame.union.case !== 'vp9s') return;
    for (const part of frame.union.value.frames) this.decode(part);
  }

  private decode(part: EncodedVideoFrame) {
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
      this.restart();
      this.refresh();
    }
  }

  close() {
    if (this.decoder && this.decoder.state !== 'closed') this.decoder.close();
  }
}
