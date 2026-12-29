/** A borda dos dois lados, e o nome do computador preso por cima dela, do lado de fora. */
const EDGE = 6;
const LABEL = 28;

/** A imagem de lá dentro da moldura, que fica justa nela. */
export class Frame {
  private actual = false;

  constructor(
    private readonly area: HTMLElement,
    private readonly canvas: HTMLCanvasElement,
  ) {
    new ResizeObserver(() => this.fit()).observe(area);
    // O vídeo muda o tamanho do quadro sozinho: outro monitor, outra resolução.
    new MutationObserver(() => this.fit()).observe(canvas, { attributeFilter: ['width', 'height'] });
  }

  get isActualSize() {
    return this.actual;
  }

  set isActualSize(value: boolean) {
    this.actual = value;
    this.area.classList.toggle('scrolls', value);
    this.fit();
  }

  private fit() {
    const full = document.body.classList.contains('full');
    const { width, height } = fitted(
      { width: this.canvas.width, height: this.canvas.height },
      {
        width: this.area.clientWidth - (full ? 0 : EDGE),
        height: this.area.clientHeight - (full ? 0 : EDGE + LABEL),
      },
      this.actual ? 1 / (window.devicePixelRatio || 1) : undefined,
    );
    this.canvas.style.width = `${width}px`;
    this.canvas.style.height = `${height}px`;
  }
}

type Size = { width: number; height: number };

/** `scale` ausente: a maior que cabe inteira, sem esticar para os lados. */
export function fitted(image: Size, area: Size, scale?: number): Size {
  const by = scale ?? Math.min(area.width / image.width, area.height / image.height);
  return {
    width: Math.max(1, Math.floor(image.width * by)),
    height: Math.max(1, Math.floor(image.height * by)),
  };
}
