export type Size = { width: number; height: number };

/** A maior resolução de lá que cabe inteira no monitor daqui. */
export function bestResolution(available: Size[], here: Size): Size | undefined {
  const area = ({ width, height }: Size) => width * height;
  return available
    .filter((r) => r.width <= here.width && r.height <= here.height)
    .reduce<Size | undefined>((best, r) => (!best || area(r) > area(best) ? r : best), undefined);
}

export const sameSize = (a: Size, b: Size) => a.width === b.width && a.height === b.height;
export const inWords = ({ width, height }: Size) => `${width}×${height}`;

/** Em pontos de verdade: com o Windows em 125%, o navegador diz um número menor. */
export const thisMonitor = (): Size => ({
  width: Math.round(window.screen.width * window.devicePixelRatio),
  height: Math.round(window.screen.height * window.devicePixelRatio),
});
