import type { CursorData } from './gerado/message_pb';
import { inflate } from './texto';

/** O navegador recusa maior que isto, e o ponteiro sumiria. */
const MAX = 128;

/** O ponteiro de lá vira o daqui: anda junto da mão, sem esperar a rede. */
export class Pointer {
  private readonly shapes = new Map<string, string>();

  constructor(private readonly canvas: HTMLElement) {}

  learn(data: CursorData) {
    try {
      this.shapes.set(data.id, shape(data));
    } catch {
      this.shapes.set(data.id, 'default');
    }
    this.use(data.id);
  }

  use(id: string) {
    this.canvas.style.cursor = this.shapes.get(id) ?? 'default';
  }
}

function shape({ width, height, hotx, hoty, colors }: CursorData): string {
  if (width < 1 || height < 1 || width > MAX || height > MAX) return 'default';
  const pixels = inflate(colors);
  if (pixels.length !== width * height * 4) return 'default';
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const image = new ImageData(new Uint8ClampedArray(pixels), width, height);
  canvas.getContext('2d')?.putImageData(image, 0, 0);
  return `url(${canvas.toDataURL()}) ${hotx} ${hoty}, default`;
}
